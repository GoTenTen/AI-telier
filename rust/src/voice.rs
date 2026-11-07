//! Dictation: the microphone, and Whisper turning what it heard into text. Whisper
//! runs on this PC, started for one phrase at a time: nothing stays in memory, and
//! the voice goes nowhere.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::system::NO_WINDOW;

pub const RATE: u32 = 16000;
/// Forgetting the button should not fill the memory.
const LONGEST: Duration = Duration::from_secs(5 * 60);
const SHORTEST_SAMPLES: usize = RATE as usize / 4;
const TRANSCRIBING_AT_MOST: Duration = Duration::from_secs(180);
/// Words Whisper could not guess from French alone.
const VOCABULARY: &str = "Claude, Antigravity, Gemini, Ai-telier, Roblox, Rojo, Luau, commit, merge, branche, mission, session, terminal, studs, spawn.";

/// What Whisper was measured to need on the graphics card, 1.03 GB, and some margin.
const CARD_NEED_MIB: u64 = 1400;
const SPECTRUM_WINDOW: usize = 512;
const SPECTRUM_BANDS: [f32; 5] = [250.0, 500.0, 1000.0, 2000.0, 3500.0];

/// Records until told to stop, adding to what is shared as it goes.
pub type Microphone = Arc<dyn Fn(Arc<AtomicBool>, Arc<Mutex<Vec<i16>>>) -> Result<(), String> + Send + Sync>;

/// Whether Whisper fits on the card next to whatever already fills it, such as a local model.
pub fn card_has_room(used_mib: u64, total_mib: u64) -> bool {
    total_mib.saturating_sub(used_mib) >= CARD_NEED_MIB
}

/// How strong the voice is around each band's pitch just now, each from 0 to 1.
pub fn spectrum(samples: &[i16]) -> [f32; 5] {
    let window = &samples[samples.len().saturating_sub(SPECTRUM_WINDOW)..];
    SPECTRUM_BANDS.map(|pitch| {
        if window.is_empty() {
            return 0.0;
        }
        // Goertzel: the strength of one pitch, without a whole Fourier transform.
        let step = 2.0 * (std::f32::consts::TAU * pitch / RATE as f32).cos();
        let (mut before, mut older) = (0.0f32, 0.0f32);
        for sample in window {
            let now = *sample as f32 / 32768.0 + step * before - older;
            older = before;
            before = now;
        }
        let strength = (before * before + older * older - step * before * older).max(0.0).sqrt() * 2.0 / window.len() as f32;
        // In decibels, as the ear hears it: -60 dB and below is silence.
        ((20.0 * strength.max(1e-6).log10() + 60.0) / 50.0).clamp(0.0, 1.0)
    })
}

pub fn long_enough(samples: &[i16]) -> bool {
    samples.len() >= SHORTEST_SAMPLES
}

/// Listens on the player's default microphone.
pub fn record(stop: Arc<AtomicBool>, heard: Arc<Mutex<Vec<i16>>>) -> Result<(), String> {
    use windows_sys::Win32::Media::Audio::{
        CALLBACK_NULL, HWAVEIN, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveInAddBuffer, waveInClose, waveInOpen,
        waveInPrepareHeader, waveInReset, waveInStart, waveInUnprepareHeader,
    };
    const BUFFERS: usize = 4;
    const SAMPLES: usize = RATE as usize / 10;
    const HEADER: u32 = size_of::<WAVEHDR>() as u32;
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0,
    };
    let mut device: HWAVEIN = std::ptr::null_mut();
    // SAFETY: the format lives through the call, and no callback is asked for.
    if unsafe { waveInOpen(&mut device, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL) } != 0 {
        return Err("le micro ne répond pas : vérifie qu'il est branché et que Windows autorise les applications à l'utiliser".to_owned());
    }
    // Boxed: Windows keeps these addresses while it fills them.
    let mut memory: Vec<Box<[i16; SAMPLES]>> = (0..BUFFERS).map(|_| Box::new([0; SAMPLES])).collect();
    let mut headers: Vec<Box<WAVEHDR>> = memory.iter_mut().map(|buffer| {
        // SAFETY: all zeros is an empty header.
        let mut header: Box<WAVEHDR> = Box::new(unsafe { std::mem::zeroed() });
        header.lpData = buffer.as_mut_ptr() as *mut u8;
        header.dwBufferLength = (SAMPLES * 2) as u32;
        header
    }).collect();
    // SAFETY: from here to the end, the headers and their memory outlive the device, closed below.
    unsafe {
        for header in &mut headers {
            waveInPrepareHeader(device, &mut **header, HEADER);
            waveInAddBuffer(device, &mut **header, HEADER);
        }
        waveInStart(device);
    }
    let mut next = 0;
    let started = Instant::now();
    // Read from memory each time: Windows writes there behind our back. Its fields are packed.
    let is_done = |header: &WAVEHDR| unsafe { std::ptr::addr_of!(header.dwFlags).read_unaligned() } & WHDR_DONE != 0;
    fn take(samples: &Mutex<Vec<i16>>, buffer: &[i16], header: &WAVEHDR) {
        // SAFETY: Windows has finished with a header it marked done.
        let bytes = unsafe { std::ptr::addr_of!(header.dwBytesRecorded).read_unaligned() } as usize;
        samples.lock().unwrap().extend_from_slice(&buffer[..(bytes / 2).min(buffer.len())]);
    }
    while !stop.load(Ordering::SeqCst) && started.elapsed() < LONGEST {
        if is_done(&headers[next]) {
            take(&heard, &memory[next][..], &headers[next]);
            headers[next].dwFlags &= !WHDR_DONE;
            headers[next].dwBytesRecorded = 0;
            // SAFETY: it is prepared and back in our hands.
            unsafe { waveInAddBuffer(device, &mut *headers[next], HEADER) };
            next = (next + 1) % BUFFERS;
        } else {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    // SAFETY: stopping gives every header back, marked done, before they are unprepared.
    unsafe { waveInReset(device) };
    for offset in 0..BUFFERS {
        let at = (next + offset) % BUFFERS;
        if is_done(&headers[at]) {
            take(&heard, &memory[at][..], &headers[at]);
        }
    }
    // SAFETY: as above; the device goes before the memory does.
    unsafe {
        for header in &mut headers {
            waveInUnprepareHeader(device, &mut **header, HEADER);
        }
        waveInClose(device);
    }
    Ok(())
}

pub fn wav_from_samples(samples: &[i16]) -> Vec<u8> {
    let bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for sample in samples {
        out.extend(sample.to_le_bytes());
    }
    out
}

/// What was said, on one line. Whisper marks silence and noises in brackets, and
/// from silence it sometimes invents the credits of the videos it learned from.
/// No control character gets out of here: a dictated text never presses a key.
pub fn clean_transcript(raw: &str) -> String {
    let said: Vec<&str> = raw.lines().map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| !((line.starts_with('[') && line.ends_with(']')) || (line.starts_with('(') && line.ends_with(')'))))
        .filter(|line| !line.to_lowercase().starts_with("sous-titr"))
        .collect();
    said.join(" ").chars().filter(|c| !c.is_control()).collect()
}

fn run_whisper(whisper: &Path, model: &Path, sound: &Path, out: &Path, gpu: bool) -> Result<String, String> {
    let mut command = Command::new(whisper);
    command.creation_flags(NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.arg("-m").arg(model).arg("-f").arg(sound).args(["-l", "fr", "-nt", "-np", "-otxt", "--prompt", VOCABULARY]).arg("-of").arg(out);
    if !gpu {
        command.arg("-ng");
    }
    let mut child = command.spawn().map_err(|error| format!("Whisper n'a pas démarré : {error}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return Err("Whisper a échoué".to_owned()),
            Ok(None) if started.elapsed() > TRANSCRIBING_AT_MOST => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Whisper a mis trop de temps".to_owned());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    fs::read_to_string(out.with_extension("txt")).map_err(|_| "Whisper n'a rien rendu".to_owned())
}

/// What was said so far, for the player to see while speaking: on the card or not at all.
pub fn transcribe_quickly(whisper: &Path, model: &Path, samples: &[i16], folder: &Path) -> Result<String, String> {
    transcribe_with(whisper, model, samples, folder, false)
}

/// The text of a recording. The graphics card is the quick way; should it refuse
/// all the same, the processor does it, slower. Nothing is kept.
pub fn transcribe(whisper: &Path, model: &Path, samples: &[i16], folder: &Path) -> Result<String, String> {
    transcribe_with(whisper, model, samples, folder, true)
}

fn transcribe_with(whisper: &Path, model: &Path, samples: &[i16], folder: &Path, slow_if_needed: bool) -> Result<String, String> {
    if !whisper.is_file() || !model.is_file() {
        return Err("Whisper n'est pas installé".to_owned());
    }
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let name = crate::system::random_id();
    let (sound, out) = (folder.join(format!("{name}.wav")), folder.join(&name));
    fs::write(&sound, wav_from_samples(samples)).map_err(|error| error.to_string())?;
    let text = run_whisper(whisper, model, &sound, &out, true).or_else(|problem| {
        if slow_if_needed { run_whisper(whisper, model, &sound, &out, false) } else { Err(problem) }
    });
    let _ = fs::remove_file(&sound);
    let _ = fs::remove_file(out.with_extension("txt"));
    text.map(|raw| clean_transcript(&raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_says_what_whisper_needs() {
        let wav = wav_from_samples(&[1, -1, 300]);
        assert_eq!(wav.len(), 44 + 6);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36 + 6);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1, "mono");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16000);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16, "bits");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
        assert_eq!(i16::from_le_bytes(wav[46..48].try_into().unwrap()), -1);
    }

    #[test]
    fn only_what_was_said_comes_out() {
        assert_eq!(clean_transcript(" Bonjour à tous.\n  Ça marche ?\n"), "Bonjour à tous. Ça marche ?");
        for nothing in ["", "\n \n", "[BLANK_AUDIO]", " [Musique]\n(applaudissements)", "Sous-titrage Société Radio-Canada", "Sous-titres réalisés par la communauté"] {
            assert_eq!(clean_transcript(nothing), "", "{nothing:?}");
        }
        assert_eq!(clean_transcript("[inaudible] puis la suite"), "[inaudible] puis la suite", "said around it");
    }

    #[test]
    fn a_dictated_text_never_presses_a_key() {
        let text = clean_transcript("rm -rf\r\n\x1b[201~\x03 la suite\x7f\t");
        assert!(!text.chars().any(char::is_control), "{text:?}");
        assert!(text.contains("la suite"));
    }

    #[test]
    fn the_spectrum_follows_the_pitch_and_the_volume() {
        let tone = |pitch: f32, level: f32| -> Vec<i16> {
            (0..1024).map(|at| ((std::f32::consts::TAU * pitch * at as f32 / RATE as f32).sin() * level * 32767.0) as i16).collect()
        };
        assert_eq!(spectrum(&[]), [0.0; 5]);
        assert_eq!(spectrum(&vec![0; 1024]), [0.0; 5], "silence");
        for (band, pitch) in SPECTRUM_BANDS.iter().enumerate() {
            let bands = spectrum(&tone(*pitch, 0.3));
            let strongest = (0..5).max_by(|a, b| bands[*a].total_cmp(&bands[*b])).unwrap();
            assert_eq!(strongest, band, "{pitch}: {bands:?}");
        }
        assert!(spectrum(&tone(1000.0, 0.5))[2] > spectrum(&tone(1000.0, 0.01))[2], "louder is higher");
        assert!(spectrum(&tone(1000.0, 1.0)).iter().all(|band| (0.0..=1.0).contains(band)));
    }

    #[test]
    fn whisper_needs_its_room_on_the_card() {
        assert!(card_has_room(2000, 12282), "a card with room");
        assert!(card_has_room(10882, 12282), "just enough");
        assert!(!card_has_room(10883, 12282), "just too little");
        assert!(!card_has_room(11800, 12282), "a local model filling it");
        assert!(!card_has_room(13000, 12282), "never a negative");
    }

    #[test]
    fn too_short_is_a_slip_of_the_finger() {
        assert!(!long_enough(&[0; 100]));
        assert!(long_enough(&[0; 8000]));
    }

    #[test]
    fn missing_whisper_is_said_plainly() {
        let nowhere = Path::new(r"C:\nowhere\at-all.exe");
        assert_eq!(transcribe(nowhere, nowhere, &[0; 8000], &std::env::temp_dir()), Err("Whisper n'est pas installé".to_owned()));
    }
}
