//! The window's sounds, one for each thing the player should know, and what
//! decides which one to play. Made here: no file to ship.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

const RATE: u32 = 22050;
/// After answering a request, a chief going quiet is no news.
const ANSWER_QUIET: f64 = 60.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    Request,
    Blocked,
    Error,
    Done,
}

/// The order of the button that plays them all.
pub const ORDER: [Sound; 4] = [Sound::Request, Sound::Blocked, Sound::Error, Sound::Done];

impl Sound {
    pub fn name(self) -> &'static str {
        match self {
            Sound::Request => "Demande",
            Sound::Blocked => "Blocage",
            Sound::Error => "Erreur",
            Sound::Done => "Tâche finie",
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Sound::Request => "un super agent demande quelque chose au chef",
            Sound::Blocked => "une session attend que toi tu répondes",
            Sound::Error => "un agent ou des tests ont échoué, ou une action a raté",
            Sound::Done => "une session ou un agent a fini",
        }
    }

    /// Its notes: (frequency, milliseconds). Each has its own shape: a question
    /// going up, a knock, a fall, a little fanfare. A frequency of 0 is a silence.
    fn notes(self) -> &'static [(f64, u32)] {
        match self {
            Sound::Request => &[(660.0, 130), (990.0, 200)],
            Sound::Blocked => &[(300.0, 130), (0.0, 70), (300.0, 130), (0.0, 70), (300.0, 200)],
            Sound::Error => &[(494.0, 170), (370.0, 170), (247.0, 320)],
            Sound::Done => &[(523.0, 100), (659.0, 100), (784.0, 100), (1047.0, 260)],
        }
    }

    pub fn milliseconds(self) -> u32 {
        self.notes().iter().map(|note| note.1).sum()
    }

    fn index(self) -> usize {
        ORDER.iter().position(|sound| *sound == self).expect("all of them are in the order")
    }
}

/// The sound as a whole .wav file: 16-bit, mono, at a volume from 0 to 100.
pub fn wav(sound: Sound, volume: u8) -> Vec<u8> {
    // Squared, as the ear hears it: half way sounds about half as loud.
    let level = (volume.min(100) as f64 / 100.0).powi(2);
    let mut samples: Vec<i16> = Vec::new();
    for &(frequency, milliseconds) in sound.notes() {
        let count = RATE * milliseconds / 1000;
        for at in 0..count {
            // In and out softly, or each note clicks.
            let edge = (at.min(count - at) as f64 / (RATE as f64 * 0.008)).min(1.0);
            let wave = (2.0 * PI * frequency * at as f64 / RATE as f64).sin();
            // The error is harsher: its wave is clipped.
            let wave = if sound == Sound::Error { (wave * 3.0).clamp(-1.0, 1.0) * 0.7 } else { wave };
            samples.push((wave * edge * level * 0.45 * i16::MAX as f64) as i16);
        }
    }
    let size = (samples.len() * 2) as u32;
    let mut file = Vec::with_capacity(44 + size as usize);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + size).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes()); // plain samples
    file.extend_from_slice(&1u16.to_le_bytes()); // one channel
    file.extend_from_slice(&RATE.to_le_bytes());
    file.extend_from_slice(&(RATE * 2).to_le_bytes());
    file.extend_from_slice(&2u16.to_le_bytes());
    file.extend_from_slice(&16u16.to_le_bytes());
    file.extend_from_slice(b"data");
    file.extend_from_slice(&size.to_le_bytes());
    for sample in samples {
        file.extend_from_slice(&sample.to_le_bytes());
    }
    file
}

/// Plays it without waiting, at a volume from 0 to 100. A new sound cuts the one before.
pub fn play(sound: Sound, volume: u8) {
    use windows_sys::Win32::Media::Audio::{PlaySoundA, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    if volume == 0 {
        return;
    }
    // Each file made once, and kept for good: Windows reads it while it plays,
    // even after the player has moved the volume. Few of them: 4 sounds, steps of 5.
    static FILES: OnceLock<Mutex<HashMap<(usize, u8), &'static [u8]>>> = OnceLock::new();
    let file: &'static [u8] = *FILES.get_or_init(Default::default).lock().unwrap().entry((sound.index(), volume))
        .or_insert_with(|| Vec::leak(wav(sound, volume)));
    // SAFETY: the file lives as long as the program, as an asynchronous sound needs.
    unsafe { PlaySoundA(file.as_ptr(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}

/// Remembers what was already said, to play a sound only for what just happened.
#[derive(Default)]
pub struct Watch {
    started: bool,
    known: HashSet<String>,
    notice: String,
}

impl Watch {
    /// The one sound to play for what changed in the state, the most urgent if
    /// several things did. The first look only takes note of what is already there.
    pub fn next(&mut self, state: &Value, notice: &str, now: f64) -> Option<Sound> {
        let mut seen = HashSet::new();
        let mut heard = Vec::new();
        let mut note = |key: String, sound: Sound, seen: &mut HashSet<String>| {
            if !self.known.contains(&key) {
                heard.push(sound);
            }
            seen.insert(key);
        };
        let answered = state["answered_at"].as_f64().is_some_and(|at| now - at < ANSWER_QUIET);
        for terminal in state["terminals"].as_array().into_iter().flatten() {
            let id = terminal["id"].as_str().unwrap_or("");
            if terminal["asking"] == true {
                note(format!("asking:{id}"), Sound::Blocked, &mut seen);
            } else if terminal["waiting"] == true {
                if answered && state["chief_id"] == *id {
                    seen.insert(format!("waiting:{id}")); // it only answered a request
                } else {
                    note(format!("waiting:{id}"), Sound::Done, &mut seen);
                }
            }
        }
        for agent in state["agents"].as_array().into_iter().flatten() {
            let id = agent["id"].as_str().unwrap_or("");
            match agent["status"].as_str().unwrap_or("") {
                "failed" => note(format!("agent:{id}"), Sound::Error, &mut seen),
                "done" => note(format!("agent:{id}"), Sound::Done, &mut seen),
                _ => {}
            }
        }
        for task in state["tasks"].as_array().into_iter().flatten() {
            if task["tests"]["state"] == "failed" {
                note(format!("tests:{}:{}", task["id"], task["tests"]["started"]), Sound::Error, &mut seen);
            }
        }
        for request in state["request_ids"].as_array().into_iter().flatten() {
            note(format!("request:{request}"), Sound::Request, &mut seen);
        }
        if !notice.is_empty() && notice != self.notice {
            heard.push(Sound::Error);
        }
        self.notice = notice.to_owned();
        self.known = seen;
        let was_started = std::mem::replace(&mut self.started, true);
        if !was_started {
            return None;
        }
        [Sound::Error, Sound::Blocked, Sound::Request, Sound::Done].into_iter().find(|sound| heard.contains(sound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn empty() -> Value {
        json!({"terminals": [], "agents": [], "tasks": [], "request_ids": []})
    }

    fn started() -> Watch {
        let mut watch = Watch::default();
        assert_eq!(watch.next(&empty(), "", 0.0), None);
        watch
    }

    #[test]
    fn each_sound_is_a_real_file_and_its_own() {
        let files: Vec<Vec<u8>> = ORDER.iter().map(|sound| wav(*sound, 100)).collect();
        for (at, file) in files.iter().enumerate() {
            assert_eq!(&file[..4], b"RIFF");
            assert_eq!(&file[8..12], b"WAVE");
            assert_eq!(u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize, file.len() - 8);
            assert_eq!(u32::from_le_bytes(file[40..44].try_into().unwrap()) as usize, file.len() - 44);
            assert!(file[44..].chunks(2).any(|s| i16::from_le_bytes([s[0], s[1]]).abs() > 5000), "not silent");
            assert!(files[at + 1..].iter().all(|other| other != file), "all different");
        }
        let time = |file: &Vec<u8>| (file.len() - 44) as f64 / 2.0 / RATE as f64;
        assert!(files.iter().all(|file| time(file) > 0.25 && time(file) < 1.0), "short, and long enough to hear");
    }

    #[test]
    fn the_volume_lowers_the_sound_and_nothing_else() {
        let peak = |volume: u8| wav(Sound::Done, volume)[44..].chunks(2).map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs()).max().unwrap();
        assert!(peak(100) > peak(50) && peak(50) > peak(25) && peak(25) > peak(5), "{} {} {}", peak(100), peak(50), peak(25));
        assert_eq!(peak(0), 0, "silent");
        assert_eq!(peak(200), peak(100), "never louder than full");
        assert_eq!(wav(Sound::Done, 50).len(), wav(Sound::Done, 100).len(), "the same notes");
    }

    #[test]
    fn what_is_already_there_at_the_start_says_nothing() {
        let mut watch = Watch::default();
        let state = json!({"terminals": [{"id": "t", "waiting": true}], "agents": [{"id": "a", "status": "failed"}], "request_ids": ["r"]});
        assert_eq!(watch.next(&state, "", 0.0), None);
        assert_eq!(watch.next(&state, "", 1.0), None);
    }

    #[test]
    fn each_thing_has_its_sound_once() {
        let mut watch = started();
        let request = json!({"request_ids": ["r1"]});
        assert_eq!(watch.next(&request, "", 1.0), Some(Sound::Request));
        assert_eq!(watch.next(&request, "", 2.0), None, "once");
        assert_eq!(watch.next(&json!({"request_ids": ["r1", "r2"]}), "", 3.0), Some(Sound::Request), "a new one");

        let mut watch = started();
        let blocked = json!({"terminals": [{"id": "t", "asking": true, "waiting": true}]});
        assert_eq!(watch.next(&blocked, "", 1.0), Some(Sound::Blocked), "not taken for the end of its work");
        assert_eq!(watch.next(&blocked, "", 2.0), None);
        assert_eq!(watch.next(&empty(), "", 3.0), None);
        assert_eq!(watch.next(&blocked, "", 4.0), Some(Sound::Blocked), "asks again");

        let mut watch = started();
        assert_eq!(watch.next(&json!({"terminals": [{"id": "t", "waiting": true}]}), "", 1.0), Some(Sound::Done));

        let mut watch = started();
        assert_eq!(watch.next(&json!({"agents": [{"id": "a", "status": "running"}]}), "", 1.0), None);
        assert_eq!(watch.next(&json!({"agents": [{"id": "a", "status": "done"}]}), "", 2.0), Some(Sound::Done));

        let mut watch = started();
        assert_eq!(watch.next(&json!({"agents": [{"id": "a", "status": "failed"}]}), "", 1.0), Some(Sound::Error));

        let mut watch = started();
        let failed = |at: i32| json!({"tasks": [{"id": "t", "tests": {"state": "failed", "started": at}}]});
        assert_eq!(watch.next(&failed(1), "", 1.0), Some(Sound::Error));
        assert_eq!(watch.next(&failed(1), "", 2.0), None);
        assert_eq!(watch.next(&failed(2), "", 3.0), Some(Sound::Error), "another run");

        let mut watch = started();
        assert_eq!(watch.next(&empty(), "Ça a raté", 1.0), Some(Sound::Error));
        assert_eq!(watch.next(&empty(), "Ça a raté", 2.0), None);
        assert_eq!(watch.next(&empty(), "", 3.0), None);
    }

    #[test]
    fn the_most_urgent_wins_when_several_happen() {
        let mut watch = started();
        let state = json!({"terminals": [{"id": "t", "waiting": true}, {"id": "u", "asking": true}], "request_ids": ["r"]});
        assert_eq!(watch.next(&state, "", 1.0), Some(Sound::Blocked));
        let mut watch = started();
        assert_eq!(watch.next(&state, "Raté", 1.0), Some(Sound::Error));
    }

    #[test]
    fn a_chief_that_only_answered_a_request_is_no_news() {
        let mut watch = started();
        let quiet = json!({"terminals": [{"id": "chief", "waiting": true}], "chief_id": "chief", "answered_at": 100.0});
        assert_eq!(watch.next(&quiet, "", 110.0), None);
        let mut watch = started();
        assert_eq!(watch.next(&quiet, "", 200.0), Some(Sound::Done), "long after, it is news");
        let mut watch = started();
        let other = json!({"terminals": [{"id": "other", "waiting": true}], "chief_id": "chief", "answered_at": 100.0});
        assert_eq!(watch.next(&other, "", 110.0), Some(Sound::Done), "another session");
    }
}
