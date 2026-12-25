//! What each AI's plan is worth in tokens. For every five hours of a plan, a line in
//! `consommation.json` says how far its limits went and the tokens spent since they were at 0 %.
//!
//! The limits come from `/usage`. The tokens come from the conversations each AI keeps on this
//! PC, whoever opened them: Claude Code in a terminal counts as much as in the Ai-telier. Only
//! numbers are kept, never a word of a conversation.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::system::{local_time, unix_time};

pub const FILE: &str = "consommation.json";
const SESSION: f64 = 5.0 * 3600.0;
const WEEK: f64 = 7.0 * 86400.0;
/// Two readings of the same limit may say its end a little differently.
const SAME: f64 = 1800.0;
/// Below this, a percentage rounded to one says too little to guess the whole.
const ENOUGH: f64 = 5.0;

/// One answer of a model.
#[derive(Clone, Debug, PartialEq)]
struct Answer {
    at: f64,
    model: String,
    read: u64,
    written: u64,
    again: u64,
}

/// How far a limit is, and when it goes back to 0 %.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    pub used: f64,
    pub ends: f64,
}

/// What `/usage` said of one AI.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub ai: String,
    pub session: Limit,
    pub week: Option<Limit>,
}

/// The answers of the last days, each file read once: only what was added to it is read again.
#[derive(Default)]
pub struct Ledger {
    read_to: HashMap<PathBuf, u64>,
    claude: HashMap<String, Answer>,
    antigravity: HashMap<String, Answer>,
}

/// "2026-12-25T15:03:08.828Z" or "2026-12-25 15:03:08 UTC".
fn moment(text: &str) -> Option<f64> {
    let mut parts = text.split(|c: char| !c.is_ascii_digit()).filter(|part| !part.is_empty()).map(|part| part.parse::<u16>().ok());
    let mut next = || parts.next().flatten();
    Some(unix_time([next()?, next()?, next()?, next()?, next()?, next()?]))
}

fn clock(at: f64) -> String {
    local_time(at).map(|[year, month, day, hour, minute]| format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}")).unwrap_or_default()
}

/// When a limit ends, from "25 déc. 18:10" on the player's clock: the first such moment to come.
fn coming(resets: &str, now: f64, within: f64) -> Option<f64> {
    let day: u16 = resets.split_whitespace().next()?.parse().ok()?;
    let (hour, minute) = resets.split_whitespace().last()?.split_once(':')?;
    let (hour, minute): (u16, u16) = (hour.parse().ok()?, minute.parse().ok()?);
    let start = (now / 60.0).floor() * 60.0;
    (0..=(within / 60.0) as u32 + 10).map(|step| start + f64::from(step) * 60.0)
        .find(|at| local_time(*at).is_some_and(|[_, _, d, h, m]| (d, h, m) == (day, hour, minute)))
}

/// Claude's limits, as `claude_info::usage` gives them.
pub fn claude_reading(limits: &[Value], now: f64) -> Option<Reading> {
    let limit = |name: &str, within: f64| {
        let found = limits.iter().find(|limit| limit["name"] == name)?;
        Some(Limit { used: found["percent"].as_f64()?, ends: coming(found["resets"].as_str()?, now, within)? })
    };
    Some(Reading { ai: "Claude".to_owned(), session: limit("Session", SESSION)?, week: limit("Semaine", WEEK) })
}

/// Antigravity's, one for each family of models, as `antigravity::usage` gives them.
pub fn antigravity_readings(limits: &[Value], now: f64) -> Vec<Reading> {
    let limit = |group: &Value, window: &str| {
        let found = limits.iter().find(|limit| limit["group"] == *group && limit["window"] == window)?;
        let ends = moment(found["resets"].as_str()?).filter(|ends| *ends > now)?;
        Some(Limit { used: found["used"].as_f64()?, ends })
    };
    limits.iter().filter(|found| found["window"] == "5 h").filter_map(|found| {
        let group = &found["group"];
        Some(Reading { ai: format!("Antigravity {}", group.as_str()?), session: limit(group, "5 h")?, week: limit(group, "sem.") })
    }).collect()
}

/// Every conversation file under a folder, sub agents' too, written to since a moment.
fn conversations(folder: &Path, since: f64, deep: u8, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() {
            if deep > 0 {
                conversations(&path, since, deep - 1, found);
            }
        } else if path.extension().is_some_and(|end| end == "jsonl") && written_after(&path, since) {
            found.push(path);
        }
    }
}

fn written_after(path: &Path, since: f64) -> bool {
    fs::metadata(path).and_then(|about| about.modified()).ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|at| at.as_secs_f64() >= since)
}

fn claude_answer(line: &Value) -> Option<(String, Answer)> {
    let (message, usage) = (&line["message"], line["message"].get("usage")?);
    if line["type"] != "assistant" {
        return None;
    }
    let number = |name: &str| usage[name].as_u64().unwrap_or(0);
    Some((message["id"].as_str()?.to_owned(), Answer {
        at: moment(line["timestamp"].as_str()?)?, model: crate::claude_info::model_label(message["model"].as_str().unwrap_or("")),
        read: number("input_tokens") + number("cache_creation_input_tokens"), written: number("output_tokens"), again: number("cache_read_input_tokens"),
    }))
}

fn antigravity_answer(line: &Value, path: &Path) -> Option<(String, Answer)> {
    let number = |name: &str| line[name].as_u64().unwrap_or(0);
    line.get("output_tokens")?;
    Some((format!("{}#{}", path.display(), line["step_index"]), Answer {
        at: moment(line["created_at"].as_str()?)?, model: line["model"].as_str().unwrap_or("").to_owned(),
        read: number("input_tokens"), written: number("output_tokens"), again: number("cache_read_tokens"),
    }))
}

impl Ledger {
    /// Reads what was said since the last time.
    pub fn follow(&mut self, claude_home: &Path, gemini_home: &Path, now: f64) {
        let since = now - WEEK - 3600.0;
        let mut files = Vec::new();
        conversations(&claude_home.join("projects"), since, 4, &mut files);
        for path in files {
            Self::added(&mut self.read_to, &path, &mut self.claude, "\"usage\"", claude_answer);
        }
        for entry in fs::read_dir(gemini_home.join("antigravity-cli").join("brain")).into_iter().flatten().flatten() {
            let path = entry.path().join(".system_generated").join("logs").join("transcript.jsonl");
            if written_after(&path, since) {
                Self::added(&mut self.read_to, &path, &mut self.antigravity, "\"output_tokens\"", |line| antigravity_answer(line, &path));
            }
        }
        for answers in [&mut self.claude, &mut self.antigravity] {
            answers.retain(|_, answer| answer.at >= since);
        }
    }

    /// The whole lines added to a file. One answer is written over several lines, and again in
    /// a conversation that goes on from another: it counts once, with the most it said.
    fn added(read_to: &mut HashMap<PathBuf, u64>, path: &Path, answers: &mut HashMap<String, Answer>, sign: &str, read: impl Fn(&Value) -> Option<(String, Answer)>) {
        let Ok(mut file) = fs::File::open(path) else { return };
        let from = read_to.entry(path.to_owned()).or_default();
        let long = file.metadata().map(|about| about.len()).unwrap_or(0);
        if long < *from {
            *from = 0;
        }
        if long == *from || file.seek(SeekFrom::Start(*from)).is_err() {
            return;
        }
        let mut lines = BufReader::with_capacity(1 << 18, file);
        let mut line = Vec::new();
        while lines.read_until(b'\n', &mut line).is_ok_and(|count| count > 0) && line.ends_with(b"\n") {
            *from += line.len() as u64;
            let text = String::from_utf8_lossy(&line);
            if text.contains(sign)
                && let Some((id, answer)) = serde_json::from_str::<Value>(&text).ok().as_ref().and_then(&read)
                && answer.read + answer.written + answer.again > 0 {
                let kept = answers.entry(id).or_insert_with(|| answer.clone());
                kept.at = kept.at.min(answer.at);
                (kept.read, kept.written, kept.again) = (kept.read.max(answer.read), kept.written.max(answer.written), kept.again.max(answer.again));
            }
            line.clear();
        }
    }

    /// What one AI spent between two moments.
    fn spent(&self, ai: &str, from: f64, to: f64) -> Value {
        let gemini = |answer: &Answer| answer.model.to_lowercase().starts_with("gemini");
        let answers: Vec<&Answer> = match ai {
            "Claude" => self.claude.values().collect(),
            _ => self.antigravity.values().filter(|answer| gemini(answer) == ai.ends_with("Gemini")).collect(),
        };
        let (mut read, mut written, mut again) = (0, 0, 0);
        let mut models: BTreeMap<&str, u64> = BTreeMap::new();
        for answer in answers.into_iter().filter(|answer| (from..=to).contains(&answer.at)) {
            read += answer.read;
            written += answer.written;
            again += answer.again;
            *models.entry(&answer.model).or_default() += answer.read + answer.written;
        }
        json!({"total": read + written, "entree": read, "sortie": written, "cache_relu": again, "par_modele": models})
    }

    /// The line of the five hours being read, or None while nothing was spent.
    fn line(&self, reading: &Reading, now: f64) -> Option<Value> {
        let session = reading.session;
        let tokens = self.spent(&reading.ai, session.ends - SESSION, now);
        if session.used <= 0.0 && tokens["total"] == 0 {
            return None;
        }
        let mut line = json!({
            "ia": reading.ai, "date": clock(now), "debut": clock(session.ends - SESSION), "fin": clock(session.ends), "fin_unix": session.ends as u64,
            "pourcentage_5h": session.used, "tokens_5h": tokens,
        });
        if let Some(week) = reading.week {
            line["fin_semaine"] = json!(clock(week.ends));
            line["fin_semaine_unix"] = json!(week.ends as u64);
            line["pourcentage_semaine"] = json!(week.used);
            line["tokens_semaine"] = self.spent(&reading.ai, week.ends - WEEK, now);
        }
        Some(line)
    }

    /// Brings the file up to date with what was just read.
    pub fn note(&self, path: &Path, readings: &[Reading], now: f64) -> std::io::Result<()> {
        let mut lines = match fs::read_to_string(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
            Ok(text) => match serde_json::from_str::<Value>(&text).ok().and_then(|kept| kept["tranches"].as_array().cloned()) {
                Some(lines) => lines,
                // Changed by hand and broken: put aside, never lost.
                None => {
                    fs::rename(path, path.with_extension(format!("illisible-{}.json", now as u64)))?;
                    Vec::new()
                }
            },
        };
        let new: Vec<Value> = readings.iter().filter_map(|reading| self.line(reading, now)).collect();
        if new.is_empty() {
            return Ok(());
        }
        for line in new {
            match lines.iter_mut().rev().find(|kept| same(kept, &line, "fin_unix")) {
                Some(kept) => *kept = line,
                None => lines.push(line),
            }
        }
        let whole = json!({
            "a_savoir": "Une ligne par IA et par tranche de 5 heures, mise à jour toutes les 5 minutes quand l'Ai-telier est ouvert. \
                         total = tokens d'entrée + de sortie. cache_relu = tokens relus en mémoire, comptés à part car ils pèsent bien moins. \
                         Seul ce qui a été fait sur ce PC est compté : une discussion sur le site ou un autre appareil fait monter le pourcentage, pas les tokens.",
            "estimations": estimates(&lines), "tranches": lines,
        });
        let fresh = path.with_extension("json.new");
        fs::write(&fresh, serde_json::to_string_pretty(&whole)?)?;
        fs::rename(fresh, path)
    }
}

/// Whether two lines are about the same AI and the same stretch of time.
fn same(one: &Value, other: &Value, end: &str) -> bool {
    one["ia"] == other["ia"] && matches!((one[end].as_f64(), other[end].as_f64()), (Some(a), Some(b)) if (a - b).abs() < SAME)
}

/// For each AI, the tokens that would fill its five hours, then its week: all that was spent
/// over all that was used, so that a full stretch weighs more than one barely begun.
fn estimates(lines: &[Value]) -> Value {
    let mut all = serde_json::Map::new();
    for line in lines {
        let ai = line["ia"].as_str().unwrap_or("");
        if all.contains_key(ai) {
            continue;
        }
        let of_it: Vec<&Value> = lines.iter().filter(|line| line["ia"] == ai).collect();
        // A week is in several lines: only its last one says all of it.
        let weeks: Vec<&Value> = of_it.iter().enumerate()
            .filter(|(at, line)| !of_it[at + 1..].iter().any(|later| same(later, line, "fin_semaine_unix"))).map(|(_, line)| *line).collect();
        let whole = |lines: &[&Value], percent: &str, tokens: &str| {
            let known: Vec<(f64, f64)> = lines.iter().filter_map(|line| Some((line[percent].as_f64()?, line[tokens]["total"].as_f64()?)))
                .filter(|(used, spent)| *used >= ENOUGH && *spent > 0.0).collect();
            let (used, spent) = known.iter().fold((0.0, 0.0), |(a, b), (used, spent)| (a + used, b + spent));
            json!({"tokens_pour_100": (used > 0.0).then(|| (spent / used * 100.0).round() as u64), "mesures": known.len()})
        };
        let (session, week) = (whole(&of_it, "pourcentage_5h", "tokens_5h"), whole(&weeks, "pourcentage_semaine", "tokens_semaine"));
        all.insert(ai.to_owned(), json!({"5h": session, "semaine": week}));
    }
    Value::Object(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: f64 = 1_798_200_000.0;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("atelier-quota-{}", crate::system::random_id()));
        fs::create_dir_all(folder.join("claude/projects/game/one/subagents")).unwrap();
        folder
    }

    fn iso(at: f64) -> String {
        let days = (at / 86400.0).floor();
        let day = (0..).map(|n| (n, unix_time([2026, 12, 1, 0, 0, 0]) + f64::from(n) * 86400.0)).find(|(_, start)| *start >= days * 86400.0).unwrap().0 + 1;
        let rest = (at - days * 86400.0) as u32;
        format!("2026-12-{day:02}T{:02}:{:02}:{:02}.120Z", rest / 3600, rest / 60 % 60, rest % 60)
    }

    fn said(id: &str, at: f64, model: &str, read: u64, written: u64) -> String {
        format!("{}\n", json!({"type": "assistant", "timestamp": iso(at), "message": {"id": id, "model": model,
            "usage": {"input_tokens": read, "cache_creation_input_tokens": 100, "cache_read_input_tokens": 5000, "output_tokens": written}}}))
    }

    fn reading(used: f64, ends: f64, week: f64) -> Reading {
        Reading { ai: "Claude".to_owned(), session: Limit { used, ends }, week: Some(Limit { used: week, ends: NOON + 3.0 * 86400.0 }) }
    }

    #[test]
    fn a_moment_is_read_in_both_writings() {
        assert_eq!(moment("1970-01-02T00:00:01.5Z"), Some(86401.0));
        assert_eq!(moment("2026-12-25 20:02:36 UTC"), moment("2026-12-25T20:02:36Z"));
        assert_eq!(moment("2024-03-01T00:00:00Z").unwrap() - moment("2024-02-28T00:00:00Z").unwrap(), 2.0 * 86400.0);
        assert_eq!(moment(""), None);
        assert_eq!(moment(&iso(NOON)), Some(NOON));
    }

    #[test]
    fn the_end_of_a_limit_is_the_next_time_the_clock_says_so() {
        let ends = NOON + 2.0 * 3600.0;
        let [_, _, day, hour, minute] = local_time(ends).unwrap();
        let limits = [json!({"name": "Session", "percent": 33, "resets": format!("{day} déc. {hour}:{minute:02}")}), json!({"name": "Semaine", "percent": 17, "resets": ""})];
        assert_eq!(claude_reading(&limits, NOON), Some(Reading { ai: "Claude".to_owned(), session: Limit { used: 33.0, ends }, week: None }));
        assert_eq!(claude_reading(&limits, ends + 3600.0), None, "it is over");
        let limits = crate::antigravity::parse_usage("Gemini Models\tFive Hour Limit Remaining\t90%\t2026-12-25T20:02:36Z\nClaude and GPT models\tFive Hour Limit Remaining\t100%\t");
        let found = antigravity_readings(&limits, moment("2026-12-25T18:00:00Z").unwrap());
        assert_eq!(found, [Reading { ai: "Antigravity Gemini".to_owned(), session: Limit { used: 10.0, ends: moment("2026-12-25T20:02:36Z").unwrap() }, week: None }]);
    }

    #[test]
    fn tokens_are_counted_once_and_only_since_0_percent() {
        let top = folder();
        let (home, talk) = (top.join("claude"), top.join("claude/projects/game/one.jsonl"));
        let ends = NOON + 3600.0;
        // The five hours before, then one answer over two lines, then one cut while it is written.
        let last = said("d", NOON - 5.0, "claude-opus-5-6", 7, 3);
        fs::write(&talk, said("a", ends - SESSION - 60.0, "claude-opus-5-6", 9000, 900) + &said("b", NOON - 600.0, "claude-opus-5-6", 10, 1)
            + &said("b", NOON - 599.0, "claude-opus-5-6", 10, 40) + &last[..50]).unwrap();
        // The same answer again in a conversation that goes on from the first, and a sub agent's.
        fs::write(top.join("claude/projects/game/two.jsonl"), said("b", NOON - 600.0, "claude-opus-5-6", 10, 40)).unwrap();
        fs::write(top.join("claude/projects/game/one/subagents/s.jsonl"), said("c", NOON - 300.0, "claude-sonnet-5-6", 20, 30)).unwrap();
        let mut ledger = Ledger::default();
        ledger.follow(&home, &top, NOON);
        let spent = ledger.spent("Claude", ends - SESSION, NOON);
        assert_eq!(spent, json!({"total": 300, "entree": 230, "sortie": 70, "cache_relu": 10000, "par_modele": {"Opus 5.6": 150, "Sonnet 5.6": 150}}));
        use std::io::Write;
        fs::OpenOptions::new().append(true).open(&talk).unwrap().write_all(&last.as_bytes()[50..]).unwrap();
        ledger.follow(&home, &top, NOON);
        assert_eq!(ledger.spent("Claude", ends - SESSION, NOON)["total"], 410);
        assert_eq!(ledger.spent("Claude", ends - WEEK, NOON)["total"], 410 + 10000);
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn one_line_for_each_five_hours_and_what_a_whole_one_is_worth() {
        let top = folder();
        let (home, file) = (top.join("claude"), top.join(FILE));
        let kept = |path: &Path| serde_json::from_str::<Value>(&fs::read_to_string(path).unwrap()).unwrap();
        let ends = NOON + 3600.0;
        let mut ledger = Ledger::default();
        ledger.note(&file, &[reading(0.0, ends, 0.0)], NOON).unwrap();
        assert!(!file.exists(), "nothing was spent");
        let talk = |text: String| fs::write(home.join("projects/game/one.jsonl"), text).unwrap();
        let first = said("a", NOON - 600.0, "claude-opus-5-6", 800, 100);
        talk(first.clone());
        ledger.follow(&home, &top, NOON);
        ledger.note(&file, &[reading(10.0, ends, 2.0)], NOON).unwrap();
        // Later in the same five hours, whose end is said a minute away: the same line.
        ledger.note(&file, &[reading(20.0, ends + 60.0, 6.0)], NOON + 300.0).unwrap();
        let now = kept(&file);
        assert_eq!(now["tranches"].as_array().unwrap().len(), 1);
        assert_eq!((&now["tranches"][0]["pourcentage_5h"], &now["tranches"][0]["tokens_5h"]["total"]), (&json!(20.0), &json!(1000)));
        assert_eq!(now["tranches"][0]["date"], clock(NOON + 300.0));
        // The five hours after, in the same week.
        let later = ends + SESSION;
        talk(first + &said("b", ends + 60.0, "claude-opus-5-6", 1800, 100));
        ledger.follow(&home, &top, ends + 120.0);
        ledger.note(&file, &[reading(30.0, later, 15.0)], ends + 120.0).unwrap();
        let now = kept(&file);
        assert_eq!(now["tranches"].as_array().unwrap().len(), 2);
        assert_eq!(now["tranches"][0]["tokens_5h"]["total"], 1000, "the first one stays as it ended");
        assert_eq!(now["estimations"]["Claude"], json!({"5h": {"tokens_pour_100": 6000, "mesures": 2}, "semaine": {"tokens_pour_100": 20000, "mesures": 1}}));
        // Broken by hand: put aside, and started again.
        fs::write(&file, "{ oops").unwrap();
        ledger.note(&file, &[reading(31.0, later, 15.0)], ends + 200.0).unwrap();
        assert_eq!(kept(&file)["tranches"].as_array().unwrap().len(), 1);
        assert!(fs::read_dir(&top).unwrap().flatten().any(|entry| entry.file_name().to_string_lossy().contains("illisible")));
        fs::remove_dir_all(top).unwrap();
    }
}
