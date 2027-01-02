//! What a project's page shows besides its discussions, read from its folder:
//! its commits, its docs, its numbers, the map of its code and its art.
//!
//! Everything here only reads. Nothing is cached: the page asks again now and then.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::system::{git, git_value};

/// The kinds of art a game keeps, besides its 3D models: the folder under art/ and the name shown.
pub const ART_KINDS: [(&str, &str); 3] = [("miniatures", "Miniatures"), ("animations", "Animations"), ("ecrans", "Écrans")];

/// Folders never walked: tools' copies of other people's code and build output.
const SKIPPED: [&str; 9] = [".git", "node_modules", "target", "Packages", "ServerPackages", "DevPackages", "_Index", ".agents", ".claude"];

const SCRIPTS: [&str; 10] = ["lua", "luau", "rs", "py", "js", "ts", "tsx", "cs", "gd", "sh"];

/// Every file under `folder`, without the skipped folders, at most `limit`.
fn files_under(folder: &Path, limit: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = vec![folder.to_path_buf()];
    while let Some(place) = waiting.pop() {
        let Ok(entries) = fs::read_dir(&place) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if !SKIPPED.contains(&name.as_str()) {
                        waiting.push(path);
                    }
                }
                Ok(kind) if kind.is_file() => {
                    found.push(path);
                    if found.len() >= limit {
                        return found;
                    }
                }
                _ => {}
            }
        }
    }
    found
}

fn relative(folder: &Path, path: &Path) -> String {
    path.strip_prefix(folder).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn modified(path: &Path) -> f64 {
    fs::metadata(path).and_then(|m| m.modified()).ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

// --- Commits ----------------------------------------------------------------

/// The last commits of the project, newest first: who, when, what, how big, and
/// whether Claude wrote it with the player.
pub fn history(folder: &Path, limit: usize) -> Result<Vec<Value>, String> {
    let count = format!("-n{limit}");
    let text = git(&["log", &count, "--date-order", "--format=%x1e%H%x1f%P%x1f%an%x1f%at %ad%x1f%s%x1f%b%x1f", "--date=format-local:%z", "--shortstat"], folder)?;
    Ok(parse_history(&text))
}

pub fn parse_history(text: &str) -> Vec<Value> {
    text.split('\x1e').filter(|r| !r.trim().is_empty()).filter_map(|record| {
        let fields: Vec<&str> = record.splitn(7, '\x1f').collect();
        if fields.len() < 7 {
            return None;
        }
        let (hash, parents, author, time, subject, body, stat) = (fields[0].trim(), fields[1], fields[2], fields[3], fields[4], fields[5], fields[6]);
        let claude = body.lines().any(|l| l.to_lowercase().starts_with("co-authored-by: claude"));
        let words: Vec<&str> = body.lines().filter(|l| !l.to_lowercase().starts_with("co-authored-by:")).collect();
        let words = words.join("\n").trim().to_owned();
        let number = |name: &str| stat.split(',').find(|p| p.contains(name))
            .and_then(|p| p.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
        let merge = parents.split_whitespace().count() > 1;
        // "1700000000 +0100": the moment, and how far the player's clock is from UTC then.
        let (time, zone) = time.trim().split_once(' ').unwrap_or((time.trim(), "+0000"));
        let sign = if zone.starts_with('-') { -1.0 } else { 1.0 };
        let digits = zone.trim_start_matches(['+', '-']);
        let offset = sign * (digits.get(..2).and_then(|h| h.parse::<f64>().ok()).unwrap_or(0.0) * 3600.0
            + digits.get(2..4).and_then(|m| m.parse::<f64>().ok()).unwrap_or(0.0) * 60.0);
        // "Merge branch 'claude/x'": the branch that came in.
        let branch = subject.split('\'').nth(1).filter(|_| merge).unwrap_or("").to_owned();
        Some(json!({"hash": hash, "short": hash.get(..7).unwrap_or(hash), "author": author, "time": time.parse::<f64>().unwrap_or(0.0), "offset": offset,
                    "subject": subject, "body": words, "claude": claude, "merge": merge, "branch": branch,
                    "files": number("file"), "added": number("insertion"), "removed": number("deletion")}))
    }).collect()
}

/// The files one commit changed, with their lines added and removed.
pub fn commit_files(folder: &Path, hash: &str) -> Result<Vec<Value>, String> {
    if hash.is_empty() || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("not a commit".to_owned());
    }
    let text = git(&["show", "--numstat", "--format=", hash], folder)?;
    Ok(text.lines().filter_map(|line| {
        let mut parts = line.splitn(3, '\t');
        let (added, removed, path) = (parts.next()?, parts.next()?, parts.next()?);
        Some(json!({"path": path, "added": added.parse::<u64>().ok(), "removed": removed.parse::<u64>().ok()}))
    }).collect())
}

/// A moment as the player's calendar shows it: (year, month 1-12, day, weekday 0 = Monday, hour, minute).
pub fn local_date(time: f64, offset: f64) -> (i64, u32, u32, u32, u32, u32) {
    let seconds = (time + offset).floor() as i64;
    let days = seconds.div_euclid(86_400);
    let in_day = seconds.rem_euclid(86_400);
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    let weekday = (days + 3).rem_euclid(7) as u32; // 1970-01-01 was a Thursday
    (year, month, day, weekday, (in_day / 3600) as u32, (in_day % 3600 / 60) as u32)
}

/// The lines of a test run that say what went wrong, at most `limit`: a suite's
/// count of "0 failed" is good news and stays out.
pub fn problems(output: &str, limit: usize) -> Vec<String> {
    const SIGNS: [&str; 9] = ["fail", "error", "erreur", "panicked", "exception", "traceback", "assert", "\u{2717}", "[x]"];
    output.lines().map(str::trim_end).filter(|line| {
        let lower = line.to_lowercase();
        let good = lower.contains(" 0 failed") || lower.contains(" 0 error") || lower.contains("0 en échec") || lower.contains("[pass]");
        !line.trim().is_empty() && !good && SIGNS.iter().any(|sign| lower.contains(sign))
    }).take(limit).map(|line| crate::system::head(line, 300).to_owned()).collect()
}

// --- Docs -------------------------------------------------------------------

/// The project's notes: the Markdown files at its top and under docs/, with their title.
pub fn docs(folder: &Path) -> Vec<Value> {
    let mut found: Vec<PathBuf> = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.is_file() && extension(p) == "md").collect();
    found.sort();
    let mut under: Vec<PathBuf> = files_under(&folder.join("docs"), 2000).into_iter().filter(|p| extension(p) == "md").collect();
    under.sort();
    found.extend(under);
    found.into_iter().take(500).map(|path| {
        let text = fs::read_to_string(&path).unwrap_or_default();
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let title = text.lines().find_map(|l| l.strip_prefix("# ")).map(|t| t.trim().to_owned()).unwrap_or(stem);
        let place = relative(folder, &path);
        let group = place.rsplit_once('/').map(|(g, _)| g.to_owned()).unwrap_or_default();
        json!({"path": place, "title": title, "group": group, "updated": modified(&path), "lines": text.lines().count()})
    }).collect()
}

/// One note's text, only if it is a Markdown file inside the project.
pub fn read_doc(folder: &Path, place: &str) -> Result<String, String> {
    let path = folder.join(place);
    let (Ok(inside), Ok(root)) = (path.canonicalize(), folder.canonicalize()) else { return Err("no such note".to_owned()) };
    if !inside.starts_with(&root) || extension(&inside) != "md" {
        return Err("not a note of this project".to_owned());
    }
    fs::read_to_string(&inside).map_err(|e| e.to_string())
}

// --- Numbers ----------------------------------------------------------------

/// The project in numbers: its code, its tests, its notes, its art and its commits.
pub fn metrics(folder: &Path) -> Value {
    let files = files_under(folder, 20_000);
    let mut scripts = 0;
    let mut lines = 0;
    let mut tests = 0;
    let mut by_language: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut biggest: Vec<(u64, String)> = Vec::new();
    for path in &files {
        let ext = extension(path);
        if !SCRIPTS.contains(&ext.as_str()) {
            continue;
        }
        let count = fs::read_to_string(path).map(|t| t.lines().count() as u64).unwrap_or(0);
        scripts += 1;
        lines += count;
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if name.contains("test") || name.contains("spec") {
            tests += 1;
        }
        let entry = by_language.entry(ext).or_default();
        entry.0 += 1;
        entry.1 += count;
        biggest.push((count, relative(folder, path)));
    }
    biggest.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let art: Vec<Value> = std::iter::once(("3d", "Modèles 3D")).chain(ART_KINDS).map(|(kind, label)| {
        let count = fs::read_dir(folder.join("art").join(kind)).map(|d| d.flatten().count()).unwrap_or(0);
        json!({"kind": kind, "label": label, "count": count})
    }).collect();
    let docs = files.iter().filter(|p| extension(p) == "md").count();
    let number = |args: &[&str]| git_value(args, folder).parse::<u64>().unwrap_or(0);
    let commits = number(&["rev-list", "--count", "HEAD"]);
    let week = number(&["rev-list", "--count", "--since=7.days", "HEAD"]);
    let first = git_value(&["log", "--reverse", "--format=%at", "--max-parents=0", "HEAD"], folder).lines().next().and_then(|t| t.parse::<f64>().ok());
    let with_claude = git_value(&["log", "--format=%b", "-n", "2000"], folder).lines()
        .filter(|l| l.to_lowercase().starts_with("co-authored-by: claude")).count();
    json!({
        "files": files.len(), "scripts": scripts, "lines": lines, "tests": tests, "docs": docs,
        "languages": by_language.into_iter().map(|(ext, (count, lines))| json!({"ext": ext, "files": count, "lines": lines})).collect::<Vec<_>>(),
        "biggest": biggest.into_iter().take(6).map(|(lines, path)| json!({"path": path, "lines": lines})).collect::<Vec<_>>(),
        "art": art, "commits": commits, "week": week, "first": first, "with_claude": with_claude,
    })
}

// --- The map of the code ----------------------------------------------------

/// The game's scripts as a map: one point per script, placed in the game by the
/// Rojo project, and a line for each `require` from one to another.
pub fn code_map(folder: &Path) -> Result<Value, String> {
    let project: Value = fs::read_to_string(folder.join("default.project.json")).ok()
        .and_then(|t| serde_json::from_str(&t).ok()).ok_or("no default.project.json: not a Rojo game")?;
    let mut places = Vec::new();
    mapped_folders(&project["tree"], "", &mut places);
    let mut nodes: Vec<Value> = Vec::new();
    let mut sources: Vec<String> = Vec::new();
    for (place, path) in &places {
        let root = folder.join(path);
        for file in files_under(&root, 5000) {
            let ext = extension(&file);
            if ext != "lua" && ext != "luau" {
                continue;
            }
            let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let (base, kind) = match stem.rsplit_once('.') {
                Some((base, "server")) => (base.to_owned(), "server"),
                Some((base, "client")) => (base.to_owned(), "client"),
                Some((base, "spec")) => (base.to_owned(), "test"),
                // A module named for its tests (ArenaTests, ShopTest) is a test too.
                _ if stem.ends_with("Tests") || stem.ends_with("Test") || stem.ends_with("Spec") => (stem.clone(), "test"),
                _ => (stem.clone(), "module"),
            };
            let inner = relative(&root, &file);
            let inside = inner.rsplit_once('/').map(|(f, _)| f.replace('/', ".")).unwrap_or_default();
            // init.luau is its folder.
            let (name, group) = if base == "init" && inside.is_empty() {
                // At the top of a mapped folder, it is that place of the game itself.
                place.rsplit_once('.').map_or_else(|| (place.clone(), place.clone()), |(up, last)| (last.to_owned(), up.to_owned()))
            } else if base == "init" {
                let (up, last) = inside.rsplit_once('.').map(|(u, l)| (u.to_owned(), l.to_owned())).unwrap_or((String::new(), inside.clone()));
                (last, if up.is_empty() { place.clone() } else { format!("{place}.{up}") })
            } else {
                (base, if inside.is_empty() { place.clone() } else { format!("{place}.{inside}") })
            };
            let text = fs::read_to_string(&file).unwrap_or_default();
            nodes.push(json!({"name": name, "group": group, "service": place.split('.').next().unwrap_or(""), "kind": kind,
                              "path": relative(folder, &file), "lines": text.lines().count()}));
            sources.push(text);
        }
    }
    // A name points at every script of that name; the one nearest the caller wins.
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (at, node) in nodes.iter().enumerate() {
        by_name.entry(node["name"].as_str().unwrap_or("").to_owned()).or_default().push(at);
    }
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let mut seen = HashSet::new();
    for (from, text) in sources.iter().enumerate() {
        for wanted in required_names(text) {
            let Some(candidates) = by_name.get(&wanted) else { continue };
            let group = nodes[from]["group"].as_str().unwrap_or("");
            let to = candidates.iter().copied().filter(|c| *c != from)
                .max_by_key(|c| (nodes[*c]["group"] == group, nodes[*c]["kind"] == "module", std::cmp::Reverse(*c)));
            if let Some(to) = to && seen.insert((from, to)) {
                edges.push((from, to));
            }
        }
    }
    // The tests have no place of their own. A script everyone uses pulls less on each, and
    // those of one subject (ShopPanel, ShopPrices) hold together.
    let code: Vec<usize> = (0..nodes.len()).filter(|at| nodes[*at]["kind"] != "test").collect();
    let place: HashMap<usize, usize> = code.iter().enumerate().map(|(spot, at)| (*at, spot)).collect();
    let mut used = vec![0.0f32; code.len()];
    let inner: Vec<(usize, usize)> = edges.iter().filter_map(|(a, b)| Some((*place.get(a)?, *place.get(b)?))).collect();
    for (_, to) in &inner {
        used[*to] += 1.0;
    }
    let mut pulls: Vec<(usize, usize, f32)> = inner.iter().map(|&(a, b)| (a, b, 1.0 / used[b].sqrt())).collect();
    let subjects: Vec<String> = code.iter().map(|at| subject(nodes[*at]["name"].as_str().unwrap_or(""))).collect();
    let mut of_subject: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (spot, name) in subjects.iter().enumerate() {
        let others = of_subject.entry(name).or_default();
        if !others.is_empty() {
            pulls.push((spot, others[others.len() / 2], 0.9));
        }
        others.push(spot);
    }
    for (at, [x, y]) in code.iter().zip(layout(code.len(), &pulls, &subjects)) {
        nodes[*at]["x"] = json!(x);
        nodes[*at]["y"] = json!(y);
    }
    Ok(json!({"nodes": nodes, "edges": edges.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(),
              "places": places.iter().map(|(place, path)| json!({"place": place, "path": path})).collect::<Vec<_>>()}))
}

/// The folders a Rojo tree maps into the game: ("ReplicatedStorage.Shared", "src/shared").
fn mapped_folders(tree: &Value, at: &str, found: &mut Vec<(String, String)>) {
    let Some(fields) = tree.as_object() else { return };
    if let Some(path) = fields.get("$path").and_then(Value::as_str)
        && !SKIPPED.iter().any(|s| path.split(['/', '\\']).any(|part| part == *s)) {
        found.push((at.to_owned(), path.to_owned()));
    }
    for (name, child) in fields {
        if !name.starts_with('$') {
            let place = if at.is_empty() { name.clone() } else { format!("{at}.{name}") };
            mapped_folders(child, &place, found);
        }
    }
}

/// The scripts a script requires, by name: `require(ReplicatedStorage.Shared.Arena)`
/// and `require(x:WaitForChild("Arena"))` both name "Arena".
pub fn required_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("require(") {
        let inside = &rest[at + "require(".len()..];
        // Up to the bracket that closes it.
        let mut depth = 1;
        let mut end = inside.len();
        let mut closed = false;
        for (i, c) in inside.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        closed = true;
                        break;
                    }
                }
                '\n' => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        let call = &inside[..end];
        rest = &inside[end..];
        // A name built while running (`path .. "x"`) or a call left open is no script one can name.
        if !closed || call.contains("..") {
            continue;
        }
        let quoted: Vec<&str> = call.split('"').collect();
        let name = if quoted.len() >= 3 {
            quoted[quoted.len() - 2].to_owned()
        } else {
            call.rsplit(['.', ':']).next().unwrap_or("").trim().to_owned()
        };
        if name.starts_with(|c: char| c.is_alphabetic() || c == '_') && name.chars().all(|c| c.is_alphanumeric() || c == '_') && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// What a script is about: the first word of its name. ShopPanel and ShopsData are both "shop".
fn subject(name: &str) -> String {
    let end = name.char_indices().skip(1).find(|(_, c)| !(c.is_lowercase() || c.is_ascii_digit())).map_or(name.len(), |(at, _)| at);
    let word = name[..end].to_lowercase();
    match word.strip_suffix('s') {
        Some(one) if word.len() > 4 && !one.ends_with('s') => one.to_owned(),
        _ => word,
    }
}

/// Where each point sits on the map, in -1..1 on each side: those held by a pull (from,
/// to, how strong) close, all others apart, each group starting on its own side. The same
/// input always gives the same map. A little depth lets the points pass over each other
/// while they find their place; the map keeps none of it.
pub fn layout(count: usize, pulls: &[(usize, usize, f32)], groups: &[String]) -> Vec<[f32; 2]> {
    if count == 0 {
        return Vec::new();
    }
    let mut names: Vec<&String> = groups.iter().collect();
    names.sort();
    names.dedup();
    let mut spots: Vec<[f32; 3]> = (0..count).map(|i| {
        let side = names.iter().position(|g| *g == &groups[i]).unwrap_or(0) as f32 / names.len() as f32 * std::f32::consts::TAU;
        let spread = (i as f32 * 2.399_963).sin_cos(); // the golden angle: no two on the same spot
        let deep = (i as f32 * 0.618_034).fract() * 2.0 - 1.0;
        [side.cos() * 0.6 + spread.0 * 0.25, side.sin() * 0.6 + spread.1 * 0.25, deep * 0.3]
    }).collect();
    let ideal = (1.0 / count as f32).cbrt() * 1.5;
    let mut heat = 0.12;
    let apart = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let length = |d: [f32; 3]| (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    for _ in 0..300 {
        let mut push = vec![[0.0f32; 3]; count];
        for a in 0..count {
            for b in a + 1..count {
                let d = apart(spots[a], spots[b]);
                let far = length(d).max(0.002);
                let force = ideal * ideal / far;
                for k in 0..3 {
                    push[a][k] += d[k] / far * force;
                    push[b][k] -= d[k] / far * force;
                }
            }
        }
        for &(a, b, strength) in pulls {
            let d = apart(spots[a], spots[b]);
            let far = length(d).max(0.002);
            let force = far * far / ideal * strength;
            for k in 0..3 {
                push[a][k] -= d[k] / far * force;
                push[b][k] += d[k] / far * force;
            }
        }
        for (spot, push) in spots.iter_mut().zip(push) {
            // A pull to the middle keeps the lone ones in sight.
            let pull = [push[0] - spot[0] * 0.6, push[1] - spot[1] * 0.6, push[2] - spot[2] * 2.2];
            let strength = length(pull).max(1e-6);
            let step = strength.min(heat);
            for k in 0..3 {
                spot[k] += pull[k] / strength * step;
            }
        }
        heat *= 0.985;
    }
    // Fitted to -1..1 by the most of them, each side for itself: a few loners far out sit
    // on the edge rather than squeezing all the others into the middle.
    let fitted = [0, 1].map(|k| {
        let middle = spots.iter().map(|s| s[k]).sum::<f32>() / count as f32;
        let mut reaches: Vec<f32> = spots.iter().map(|s| (s[k] - middle).abs()).collect();
        reaches.sort_by(f32::total_cmp);
        (middle, reaches[((count as f32 * 0.97) as usize).min(count - 1)].max(1e-6))
    });
    spots.into_iter().map(|s| [0, 1].map(|k| ((s[k] - fitted[k].0) / fitted[k].1).clamp(-1.0, 1.0))).collect()
}

// --- Art ---------------------------------------------------------------------

/// The pieces of one kind of art: a picture alone, or a folder holding a preview.png.
pub fn art(folder: &Path, kind: &str) -> Result<Vec<Value>, String> {
    if !ART_KINDS.iter().any(|(k, _)| *k == kind) {
        return Err(format!("no art kind {kind}"));
    }
    let place = folder.join("art").join(kind);
    let mut pieces: Vec<Value> = fs::read_dir(&place).into_iter().flatten().flatten().filter_map(|entry| {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            return None;
        }
        if path.is_dir() {
            let inside: Vec<PathBuf> = fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            let preview = inside.iter().find(|p| p.file_name().is_some_and(|n| n == "preview.png"))
                .or_else(|| inside.iter().find(|p| extension(p) == "png")).map(|p| p.to_string_lossy().into_owned());
            let updated = inside.iter().map(|p| modified(p)).fold(modified(&path), f64::max);
            let files: Vec<String> = inside.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
            Some(json!({"name": name, "title": name.replace(['_', '-'], " "), "path": path.to_string_lossy(), "preview": preview,
                        "updated": updated, "files": files}))
        } else {
            let ext = extension(&path);
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let preview = (ext == "png").then(|| path.to_string_lossy().into_owned());
            Some(json!({"name": name, "title": stem.replace(['_', '-'], " "), "path": path.to_string_lossy(), "preview": preview,
                        "updated": modified(&path), "files": [name]}))
        }
    }).collect();
    pieces.sort_by(|a, b| b["updated"].as_f64().unwrap_or(0.0).total_cmp(&a["updated"].as_f64().unwrap_or(0.0)));
    Ok(pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let place = std::env::temp_dir().join(format!("atelier-insights-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&place);
        fs::create_dir_all(&place).unwrap();
        place
    }

    #[test]
    fn a_log_reads_as_commits_with_their_size_and_their_author() {
        let text = "\x1eaaaaaaa1111\x1fppp\x1fLEJ\x1f1700000000 +0130\x1fAdd the arena\x1fWhy it is there.\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n\x1f\n 3 files changed, 40 insertions(+), 2 deletions(-)\n\
                    \x1ebbbbbbb2222\x1fp1 p2\x1fLEJ\x1f1700000100\x1fMerge branch 'claude/arena'\x1f\x1f\n\
                    \x1eccccccc3333\x1fp\x1fLEJ\x1f1700000200\x1fDelete a file\x1f\x1f\n 1 file changed, 9 deletions(-)\n";
        let commits = parse_history(text);
        assert_eq!(commits.len(), 3);
        assert_eq!(commits[0]["short"], "aaaaaaa");
        assert_eq!((commits[0]["time"].as_f64(), commits[0]["offset"].as_f64()), (Some(1_700_000_000.0), Some(5400.0)));
        assert_eq!(commits[1]["offset"].as_f64(), Some(0.0), "no zone: UTC");
        assert_eq!(commits[0]["claude"], true);
        assert_eq!(commits[0]["body"], "Why it is there.", "the trailer is not shown as words");
        assert_eq!((commits[0]["files"].as_u64(), commits[0]["added"].as_u64(), commits[0]["removed"].as_u64()), (Some(3), Some(40), Some(2)));
        assert_eq!(commits[1]["merge"], true);
        assert_eq!(commits[1]["branch"], "claude/arena");
        assert_eq!(commits[1]["claude"], false);
        assert_eq!((commits[2]["files"].as_u64(), commits[2]["added"].as_u64(), commits[2]["removed"].as_u64()), (Some(1), Some(0), Some(9)));
        assert_eq!(commits[2]["branch"], "", "only a merge names a branch");
    }

    #[test]
    fn a_moment_lands_on_the_right_day_and_hour_of_the_players_calendar() {
        assert_eq!(local_date(0.0, 0.0), (1970, 1, 1, 3, 0, 0));
        // 2026-11-15 00:30 in Paris (UTC+1) is still the 14th, 23:30, in UTC.
        let moment = 1_794_699_000.0;
        assert_eq!(local_date(moment, 0.0), (2026, 11, 14, 5, 23, 30));
        assert_eq!(local_date(moment, 3600.0), (2026, 11, 15, 6, 0, 30));
        assert_eq!(local_date(951_782_400.0, 0.0), (2000, 2, 29, 1, 0, 0), "a leap day");
    }

    #[test]
    fn the_problems_of_a_test_run_are_its_failing_lines_not_its_good_news() {
        let output = "[PASS] arena spawns\n[FAIL] waves: expected 3, got 2\nsrc/a.luau:12: Error: nil value\n\
                      thread 'x' panicked at src/lib.rs:3\nheadless: 240 passed, 0 failed\nAll good\n";
        assert_eq!(problems(output, 10), ["[FAIL] waves: expected 3, got 2", "src/a.luau:12: Error: nil value", "thread 'x' panicked at src/lib.rs:3"]);
        assert_eq!(problems(output, 1).len(), 1);
        assert!(problems("12 passed, 0 failed\n", 10).is_empty());
    }

    #[test]
    fn a_real_repository_gives_its_history_and_the_files_of_a_commit() {
        let place = scratch("git");
        let run = |args: &[&str]| { git(args, &place).unwrap(); };
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.name", "Test"]);
        run(&["config", "user.email", "t@t"]);
        fs::write(place.join("a.luau"), "local a = 1\nreturn a\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "First\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"]);
        let commits = history(&place, 10).unwrap();
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0]["subject"], "First");
        assert_eq!(commits[0]["claude"], true);
        assert_eq!(commits[0]["added"], 2);
        assert!(commits[0]["time"].as_f64().unwrap() > 1.7e9 && commits[0]["offset"].as_f64().unwrap().abs() <= 14.0 * 3600.0);
        let files = commit_files(&place, commits[0]["hash"].as_str().unwrap()).unwrap();
        assert_eq!(files, vec![json!({"path": "a.luau", "added": 2, "removed": 0})]);
        assert!(commit_files(&place, "HEAD; rm -rf").is_err(), "only a hash is passed to git");
        let numbers = metrics(&place);
        assert_eq!((numbers["commits"].as_u64(), numbers["scripts"].as_u64(), numbers["lines"].as_u64()), (Some(1), Some(1), Some(2)));
        assert_eq!(numbers["with_claude"], 1);
        assert!(history(&scratch("nogit"), 10).is_err() || history(&scratch("nogit"), 10).unwrap().is_empty());
        let _ = fs::remove_dir_all(&place);
    }

    #[test]
    fn the_notes_are_the_markdown_at_the_top_and_under_docs_and_only_those_can_be_read() {
        let place = scratch("docs");
        fs::write(place.join("README.md"), "# The game\n\nHello").unwrap();
        fs::write(place.join("notes.txt"), "not a note").unwrap();
        fs::create_dir_all(place.join("docs/specs")).unwrap();
        fs::write(place.join("docs/specs/arena.md"), "No title here\n").unwrap();
        fs::create_dir_all(place.join("src")).unwrap();
        fs::write(place.join("src/inner.md"), "# Not a note").unwrap();
        let notes = docs(&place);
        let paths: Vec<&str> = notes.iter().map(|n| n["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["README.md", "docs/specs/arena.md"]);
        assert_eq!(notes[0]["title"], "The game");
        assert_eq!(notes[1]["title"], "arena", "no heading: the file's name");
        assert_eq!(notes[1]["group"], "docs/specs");
        assert_eq!(read_doc(&place, "README.md").unwrap(), "# The game\n\nHello");
        assert!(read_doc(&place, "notes.txt").is_err(), "only Markdown");
        assert!(read_doc(&place, "../../Windows/win.ini").is_err(), "never outside the project");
        let outside = place.parent().unwrap().join(format!("atelier-outside-{}.md", std::process::id()));
        fs::write(&outside, "secret").unwrap();
        assert!(read_doc(&place, &format!("../{}", outside.file_name().unwrap().to_string_lossy())).is_err());
        let _ = fs::remove_file(outside);
        let _ = fs::remove_dir_all(&place);
    }

    #[test]
    fn requires_name_the_script_they_load_whatever_the_way_of_writing() {
        let text = "local A = require(ReplicatedStorage.Shared.Arena)\n\
                    local B = require(script.Parent.EventBus)\n\
                    local C = require(game:GetService(\"ReplicatedStorage\"):WaitForChild(\"Shared\"):WaitForChild(\"Rarities\"))\n\
                    local D = require(script.Parent:FindFirstChild(\"Hooks\"))\n\
                    local E = require(ReplicatedStorage.Shared.Arena) -- again\n\
                    local F = require(12345678)\n\
                    local G = require(path .. \"x\"\n";
        assert_eq!(required_names(text), ["Arena", "EventBus", "Rarities", "Hooks"]);
    }

    #[test]
    fn the_map_places_the_scripts_from_the_rojo_project_and_links_their_requires() {
        let place = scratch("map");
        fs::write(place.join("default.project.json"), r#"{"name": "G", "tree": {"$className": "DataModel",
            "ReplicatedStorage": {"Shared": {"$path": "src/shared"}},
            "ServerScriptService": {"Server": {"$path": "src/server"}},
            "ServerStorage": {"ServerPackages": {"$path": "ServerPackages"}}}}"#).unwrap();
        fs::create_dir_all(place.join("src/shared/Combat")).unwrap();
        fs::create_dir_all(place.join("src/server")).unwrap();
        fs::create_dir_all(place.join("ServerPackages")).unwrap();
        fs::write(place.join("src/shared/Arena.luau"), "return {}\n").unwrap();
        fs::write(place.join("src/shared/Combat/init.luau"), "local Arena = require(script.Parent.Arena)\nreturn {}\n").unwrap();
        fs::write(place.join("src/server/Main.server.luau"), "require(ReplicatedStorage.Shared.Arena)\nrequire(ReplicatedStorage.Shared.Combat)\nrequire(ReplicatedStorage.Shared.Nowhere)\n").unwrap();
        fs::write(place.join("ServerPackages/Lib.lua"), "return {}").unwrap();
        fs::write(place.join("src/shared/ArenaTests.luau"), "return {}").unwrap();
        fs::write(place.join("src/shared/Shop.spec.luau"), "return {}").unwrap();
        fs::write(place.join("src/shared/Testing.luau"), "return {}").unwrap();
        fs::write(place.join("src/server/init.server.luau"), "return {}").unwrap();
        let map = code_map(&place).unwrap();
        let nodes = map["nodes"].as_array().unwrap();
        let find = |name: &str| nodes.iter().position(|n| n["name"] == name).unwrap();
        assert_eq!(nodes.len(), 7, "packages are someone else's code: {nodes:?}");
        assert_eq!(nodes[find("ArenaTests")]["kind"], "test", "named for its tests");
        assert_eq!(nodes[find("Shop")]["kind"], "test", "a .spec file");
        assert_eq!(nodes[find("Testing")]["kind"], "module", "only the end of the name counts");
        assert_eq!((&nodes[find("Server")]["group"], &nodes[find("Server")]["kind"]), (&json!("ServerScriptService"), &json!("server")), "init at the top of a place is that place");
        let (arena, combat, main) = (find("Arena"), find("Combat"), find("Main"));
        assert_eq!(nodes[main]["kind"], "server");
        assert_eq!(nodes[main]["group"], "ServerScriptService.Server");
        assert_eq!(nodes[combat]["group"], "ReplicatedStorage.Shared", "init.luau is its folder");
        assert_eq!(nodes[combat]["path"], "src/shared/Combat/init.luau");
        let mut edges: Vec<(usize, usize)> = map["edges"].as_array().unwrap().iter().map(|e| (e[0].as_u64().unwrap() as usize, e[1].as_u64().unwrap() as usize)).collect();
        edges.sort();
        let mut wanted = vec![(combat, arena), (main, arena), (main, combat)];
        wanted.sort();
        assert_eq!(edges, wanted, "a require to nothing known draws nothing");
        for node in nodes {
            for side in ["x", "y"] {
                assert_eq!(node[side].as_f64().is_some_and(|at| (-1.0..=1.0).contains(&at)), node["kind"] != "test", "{node}");
            }
        }
        assert!(code_map(&scratch("notrojo")).is_err());
        let _ = fs::remove_dir_all(&place);
    }

    #[test]
    fn the_layout_is_the_same_each_time_keeps_points_apart_and_linked_ones_closer() {
        let groups: Vec<String> = (0..30).map(|i| if i < 15 { "a".into() } else { "b".into() }).collect();
        let edges: Vec<(usize, usize, f32)> = (1..15).map(|i| (0, i, 1.0)).collect();
        let one = layout(30, &edges, &groups);
        assert_eq!(one, layout(30, &edges, &groups), "the same map every time");
        let far = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        for a in 0..30 {
            for b in a + 1..30 {
                assert!(far(one[a], one[b]) > 0.01, "{a} and {b} on top of each other");
            }
        }
        let linked: f32 = (1..15).map(|i| far(one[0], one[i])).sum::<f32>() / 14.0;
        let apart: f32 = (15..30).map(|i| far(one[0], one[i])).sum::<f32>() / 15.0;
        assert!(linked < apart, "linked {linked} should be closer than the others {apart}");
        for (name, about) in [("ShopPanel", "shop"), ("ShopsData", "shop"), ("Boss", "boss"), ("arena", "arena"), ("UIScale", "u"), ("", "")] {
            assert_eq!(subject(name), about, "{name}");
        }
        assert!(layout(0, &[], &[]).is_empty());
        assert_eq!(layout(1, &[], &["a".into()]).len(), 1);
    }

    #[test]
    fn art_is_pictures_or_folders_with_a_preview_newest_first() {
        let place = scratch("art");
        let shots = place.join("art/miniatures");
        fs::create_dir_all(shots.join("boss_icon")).unwrap();
        fs::write(shots.join("boss_icon/preview.png"), b"png").unwrap();
        fs::write(shots.join("boss_icon/boss.blend"), b"x").unwrap();
        fs::write(shots.join("logo.png"), b"png").unwrap();
        fs::write(shots.join(".hidden"), b"x").unwrap();
        let pieces = art(&place, "miniatures").unwrap();
        assert_eq!(pieces.len(), 2);
        let boss = pieces.iter().find(|p| p["name"] == "boss_icon").unwrap();
        assert_eq!(boss["title"], "boss icon");
        assert!(boss["preview"].as_str().unwrap().ends_with("preview.png"));
        let logo = pieces.iter().find(|p| p["name"] == "logo.png").unwrap();
        assert_eq!(logo["title"], "logo");
        assert!(art(&place, "animations").unwrap().is_empty(), "no folder, nothing");
        assert!(art(&place, "../secrets").is_err());
        let numbers = metrics(&place);
        let count = |kind: &str| numbers["art"].as_array().unwrap().iter().find(|a| a["kind"] == kind).unwrap()["count"].as_u64().unwrap();
        assert_eq!((count("miniatures"), count("animations"), count("3d")), (3, 0, 0));
        let _ = fs::remove_dir_all(&place);
    }
}
