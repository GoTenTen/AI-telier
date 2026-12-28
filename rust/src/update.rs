//! Updating the app from GitHub: the source it was built from takes what is
//! new on `main`, is built again, and the app restarts on the new program.
//!
//! The running program cannot be overwritten, but Windows lets it be renamed:
//! it is moved aside before the build, and put back if the build fails. Once the
//! new one is there it stays, as the version before: the player can go back to it,
//! from the settings or, when the app no longer opens, by the script at the top of
//! the source (`tools/previous_version.ps1` does the same renaming).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::system::{git, quiet};

/// What is new, before anything is changed.
#[derive(Debug, PartialEq)]
pub struct News {
    /// Newest first: the first line of each commit.
    pub commits: Vec<String>,
}

/// The source the program was built from: the folder holding `rust/Cargo.toml`
/// above `rust/target/release/Ai-telier.exe`.
pub fn source_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().skip(1).find(|folder| folder.join("rust").join("Cargo.toml").is_file() && folder.join(".git").exists()).map(Path::to_path_buf)
}

/// The commit this program was built from, empty when it was built without git.
pub const BUILT_FROM: &str = env!("ATELIER_COMMIT");

/// What `origin/main` has that the program, `built` from that commit, has not: its source
/// may have moved on without it, by a merge made there. Where that commit is not on
/// `origin/main`, what the source has not. Refuses, saying why, when the copy is not a
/// plain `main` that can simply move forward.
pub fn check(source: &Path, built: &str) -> Result<News, String> {
    let branch = git(&["branch", "--show-current"], source)?.trim().to_owned();
    if branch != "main" {
        return Err(format!("la source de l'Ai-telier ({}) est sur la branche « {branch} », pas sur main : un travail y est en cours. Reviens sur main, puis réessaie.", source.display()));
    }
    let changed = git(&["status", "--porcelain", "--untracked-files=no"], source)?;
    if !changed.trim().is_empty() {
        return Err(format!("des fichiers de la source de l'Ai-telier ({}) ont été modifiés sans être enregistrés : rien n'est touché.", source.display()));
    }
    git(&["fetch", "--quiet", "origin", "main"], source).map_err(|e| format!("GitHub ne répond pas : {e}"))?;
    let ahead = git(&["rev-list", "--count", "origin/main..HEAD"], source)?;
    if ahead.trim() != "0" {
        return Err("la source de l'Ai-telier a des changements qui ne sont pas sur GitHub : rien n'est touché.".to_owned());
    }
    let known = !built.is_empty() && git(&["merge-base", "--is-ancestor", built, "origin/main"], source).is_ok();
    let log = git(&["log", "--format=%s", &format!("{}..origin/main", if known { built } else { "HEAD" })], source)?;
    Ok(News { commits: log.lines().map(str::to_owned).filter(|l| !l.is_empty()).collect() })
}

/// The cargo to build with: the configured one, the one on the PATH, or rustup's.
pub fn cargo(configured: &str) -> PathBuf {
    if !configured.is_empty() {
        return PathBuf::from(configured);
    }
    let rustup = std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".cargo").join("bin").join("cargo.exe"));
    match rustup {
        Some(path) if path.is_file() => path,
        _ => PathBuf::from("cargo"),
    }
}

/// Takes `origin/main`, builds the program again in place of `exe`. On a failed
/// build, the running program is put back where it was.
pub fn install(source: &Path, exe: &Path, cargo: &Path) -> Result<String, String> {
    git(&["merge", "--ff-only", "--quiet", "origin/main"], source).map_err(|e| format!("la nouvelle version n'a pas pu être prise : {e}"))?;
    let aside = set_aside(exe)?;
    let built = quiet(cargo).args(["build", "--release"]).current_dir(source.join("rust")).output();
    let failed = match built {
        Err(error) => Some(format!("cargo n'a pas démarré : {error}")),
        Ok(done) if !done.status.success() => Some(format!("la compilation a échoué :\n{}", last_lines(&String::from_utf8_lossy(&done.stderr), 12))),
        Ok(_) if !exe.is_file() => Some("la compilation n'a pas laissé de nouveau programme".to_owned()),
        Ok(_) => None,
    };
    if let Some(problem) = failed {
        if let Some(aside) = &aside {
            let _ = std::fs::remove_file(exe);
            let _ = std::fs::rename(aside, exe);
        }
        return Err(problem);
    }
    if let Some(aside) = aside {
        keep_one(exe, &aside);
    }
    Ok("nouvelle version prête : redémarre l'Ai-telier pour l'utiliser".to_owned())
}

/// Moves the program out of the build's way. None when there was none there.
fn set_aside(exe: &Path) -> Result<Option<PathBuf>, String> {
    if !exe.is_file() {
        return Ok(None);
    }
    let aside = exe.with_file_name(format!("{}.old-{}.exe", stem(exe), crate::system::random_id()));
    std::fs::rename(exe, &aside).map_err(|e| format!("le programme n'a pas pu être mis de côté : {e}"))?;
    Ok(Some(aside))
}

fn stem(exe: &Path) -> &str {
    exe.file_stem().and_then(|s| s.to_str()).unwrap_or("Ai-telier")
}

/// The programs set aside beside `exe`.
fn all_aside(exe: &Path) -> Vec<PathBuf> {
    let start = format!("{}.old-", stem(exe));
    let Some(entries) = exe.parent().and_then(|folder| std::fs::read_dir(folder).ok()) else { return Vec::new() };
    entries.flatten().filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(&start) && n.ends_with(".exe"))).map(|e| e.path()).collect()
}

/// After a build, one version before is kept: the one just set aside. But when an
/// older one cannot be deleted, it is the one running (two updates without a
/// restart): that one is known to work, and the one between never ran.
fn keep_one(exe: &Path, aside: &Path) {
    let older: Vec<PathBuf> = all_aside(exe).into_iter().filter(|p| p != aside).collect();
    let deleted = older.iter().filter(|p| std::fs::remove_file(p).is_ok()).count();
    if deleted < older.len() {
        let _ = std::fs::remove_file(aside);
    }
}

fn built_at(exe: &Path) -> Option<f64> {
    let at = std::fs::metadata(exe).ok()?.modified().ok()?;
    Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64())
}

/// The version before, if one is kept.
fn previous(exe: &Path) -> Option<PathBuf> {
    all_aside(exe).into_iter().filter_map(|p| Some((built_at(&p)?, p))).max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p)
}

/// When the program in place and the one kept aside were built, in seconds since 1970.
pub fn versions(exe: &Path) -> Option<(f64, f64)> {
    Some((built_at(exe)?, built_at(&previous(exe)?)?))
}

/// The program in place and the one kept aside change places: done twice, it
/// changes nothing. The source is not touched.
pub fn swap(exe: &Path) -> Result<(), String> {
    let previous = previous(exe).ok_or("aucune version d'avant n'est gardée sur ce PC")?;
    let aside = set_aside(exe)?;
    if let Err(error) = std::fs::rename(&previous, exe) {
        if let Some(aside) = aside {
            let _ = std::fs::rename(aside, exe);
        }
        return Err(format!("la version d'avant n'a pas pu être remise : {error}"));
    }
    Ok(())
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

/// The state the settings show: `{"step": "checking" | "news" | "installing" | "ready" | "failed" | "latest", ...}`.
pub fn state(step: &str, said: &str, commits: &[String]) -> Value {
    json!({"step": step, "said": said, "commits": commits})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn run(args: &[&str], cwd: &Path) {
        git(args, cwd).unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    }

    fn commit(folder: &Path, file: &str, text: &str, message: &str) {
        fs::write(folder.join(file), text).unwrap();
        run(&["add", "-A"], folder);
        run(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message], folder);
    }

    /// GitHub (a bare repository), the app's source cloned from it with its
    /// program built, and someone else's clone that pushes news.
    struct Place {
        top: PathBuf,
        source: PathBuf,
        other: PathBuf,
        exe: PathBuf,
    }

    impl Place {
        fn new(name: &str) -> Self {
            let top = std::env::temp_dir().join(format!("atelier-update-{name}-{}", crate::system::random_id()));
            let (origin, source, other) = (top.join("origin.git"), top.join("source"), top.join("other"));
            fs::create_dir_all(&top).unwrap();
            run(&["init", "-q", "--bare", "-b", "main", origin.to_str().unwrap()], &top);
            run(&["clone", "-q", origin.to_str().unwrap(), source.to_str().unwrap()], &top);
            run(&["switch", "-q", "-c", "main"], &source);
            fs::create_dir_all(source.join("rust")).unwrap();
            fs::write(source.join(".gitignore"), "rust/target/\n").unwrap();
            commit(&source, "rust/Cargo.toml", "[package]\n", "Start");
            run(&["push", "-q", "origin", "main"], &source);
            run(&["clone", "-q", origin.to_str().unwrap(), other.to_str().unwrap()], &top);
            let exe = source.join("rust/target/release/Ai-telier.exe");
            fs::create_dir_all(exe.parent().unwrap()).unwrap();
            fs::write(&exe, "old program").unwrap();
            Place { top, source, other, exe }
        }

        fn news(&self, message: &str) {
            commit(&self.other, &format!("{}.txt", message.replace(' ', "_")), message, message);
            run(&["push", "-q", "origin", "main"], &self.other);
        }

        /// A cargo that writes `text` as the new program, or fails when `text` is None.
        fn cargo(&self, text: Option<&str>) -> PathBuf {
            let cargo = self.top.join(format!("cargo-{}.cmd", crate::system::random_id()));
            let body = match text {
                Some(text) => format!("@echo off\r\necho %* > \"{top}\\cargo-args.txt\"\r\necho %CD% > \"{top}\\cargo-cwd.txt\"\r\n> \"{exe}\" echo {text}\r\n", top = self.top.display(), exe = self.exe.display()),
                None => "@echo off\r\necho error[E0425]: cannot find value `x` 1>&2\r\nexit /b 101\r\n".to_owned(),
            };
            fs::write(&cargo, body).unwrap();
            cargo
        }

        fn program(&self) -> String {
            fs::read_to_string(&self.exe).unwrap().trim().to_owned()
        }

        /// What the version before holds.
        fn kept(&self) -> String {
            fs::read_to_string(previous(&self.exe).unwrap()).unwrap().trim().to_owned()
        }

        fn set_aside(&self) -> Vec<String> {
            fs::read_dir(self.exe.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".old-")).collect()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.top);
        }
    }

    #[test]
    fn the_source_is_found_above_the_program_and_only_there() {
        let place = Place::new("source");
        assert_eq!(source_of(&place.exe).as_deref(), Some(place.source.as_path()));
        assert_eq!(source_of(Path::new(r"C:\fake\Ai-telier.exe")), None, "an app copied elsewhere has no source");
        assert_eq!(source_of(&place.top.join("Ai-telier.exe")), None);
    }

    #[test]
    fn news_on_github_are_listed_newest_first_then_built_in_place() {
        let place = Place::new("news");
        assert_eq!(check(&place.source, "").unwrap(), News { commits: vec![] }, "nothing new");
        place.news("Add a button");
        place.news("Fix the colours");
        assert_eq!(check(&place.source, "").unwrap().commits, ["Fix the colours", "Add a button"]);
        assert!(!place.source.join("Add_a_button.txt").exists(), "a check changes nothing");
        assert_eq!(place.program(), "old program");

        let said = install(&place.source, &place.exe, &place.cargo(Some("new program"))).unwrap();
        assert!(said.contains("redémarre"), "{said}");
        assert!(place.source.join("Fix_the_colours.txt").is_file(), "the source moved forward");
        assert_eq!(place.program(), "new program");
        assert_eq!(fs::read_to_string(place.top.join("cargo-args.txt")).unwrap().trim(), "build --release");
        assert!(fs::read_to_string(place.top.join("cargo-cwd.txt")).unwrap().trim().ends_with("rust"), "built in rust/");
        let aside = place.set_aside();
        assert_eq!(aside.len(), 1, "the old program, moved out of the way: {aside:?}");
        assert_eq!(fs::read_to_string(place.exe.with_file_name(&aside[0])).unwrap(), "old program");
        assert_eq!(check(&place.source, "").unwrap().commits, Vec::<String>::new(), "up to date now");

        // The next update sweeps the one set aside before.
        place.news("Again");
        install(&place.source, &place.exe, &place.cargo(Some("newer program"))).unwrap();
        assert_eq!(place.program(), "newer program");
        assert_eq!(place.set_aside().len(), 1, "never more than one kept: {:?}", place.set_aside());
        assert_eq!(place.kept(), "new program", "the one just before");
    }

    /// A merge made in the source itself, then pushed: GitHub has nothing more than the source, the program lacks it.
    #[test]
    fn a_source_that_moved_on_without_its_program_still_has_news() {
        let place = Place::new("ahead");
        let built = git(&["rev-parse", "HEAD"], &place.source).unwrap().trim().to_owned();
        assert!(check(&place.source, &built).unwrap().commits.is_empty(), "up to date");
        commit(&place.source, "tick.txt", "tick", "Add a tick");
        run(&["push", "-q", "origin", "main"], &place.source);
        assert_eq!(check(&place.source, &built).unwrap().commits, ["Add a tick"]);
        install(&place.source, &place.exe, &place.cargo(Some("new program"))).unwrap();
        assert_eq!(place.program(), "new program");
        let built = git(&["rev-parse", "HEAD"], &place.source).unwrap().trim().to_owned();
        assert!(check(&place.source, &built).unwrap().commits.is_empty(), "the new program has it");
        // Built from a commit GitHub never had: what the source lacks, as without one.
        run(&["pull", "-q", "origin", "main"], &place.other);
        place.news("Another");
        assert_eq!(check(&place.source, &"0".repeat(40)).unwrap().commits, ["Another"]);
    }

    #[test]
    fn going_back_and_forth_changes_the_programs_not_the_source() {
        let place = Place::new("back");
        assert_eq!(versions(&place.exe), None, "nothing kept yet");
        assert!(swap(&place.exe).unwrap_err().contains("aucune version d'avant"));
        assert_eq!(place.program(), "old program", "still there");

        place.news("Break it");
        check(&place.source, "").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        install(&place.source, &place.exe, &place.cargo(Some("broken program"))).unwrap();
        let (now, before) = versions(&place.exe).unwrap();
        assert!(before < now, "{before} {now}");
        swap(&place.exe).unwrap();
        assert_eq!((place.program().as_str(), place.kept().as_str()), ("old program", "broken program"));
        assert_eq!(versions(&place.exe), Some((before, now)), "each keeps its date");
        assert!(place.source.join("Break_it.txt").is_file(), "the source stays where it is");
        swap(&place.exe).unwrap();
        assert_eq!((place.program().as_str(), place.kept().as_str()), ("broken program", "old program"));

        // Gone back, then the repair arrives: what is kept is the one that worked.
        swap(&place.exe).unwrap();
        place.news("Repair it");
        install(&place.source, &place.exe, &place.cargo(Some("repaired program"))).unwrap();
        assert_eq!((place.program().as_str(), place.kept().as_str()), ("repaired program", "old program"));
        assert_eq!(place.set_aside().len(), 1);
    }

    #[test]
    fn a_failed_build_keeps_the_version_before() {
        let place = Place::new("keeps");
        place.news("One");
        install(&place.source, &place.exe, &place.cargo(Some("new program"))).unwrap();
        place.news("Two");
        install(&place.source, &place.exe, &place.cargo(None)).unwrap_err();
        assert_eq!((place.program().as_str(), place.kept().as_str()), ("new program", "old program"));
        assert_eq!(place.set_aside().len(), 1);
    }

    /// With a program that really runs, which Windows lets be renamed but not deleted.
    #[test]
    fn two_updates_without_a_restart_keep_the_version_in_use() {
        let place = Place::new("twice");
        let ping = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("System32").join("PING.EXE");
        fs::copy(&ping, &place.exe).unwrap();
        let mut running = quiet(&place.exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        place.news("One");
        let first = install(&place.source, &place.exe, &place.cargo(Some("never opened")));
        place.news("Two");
        let second = install(&place.source, &place.exe, &place.cargo(Some("newest")));
        let (program, aside) = (place.program(), place.set_aside());
        let back = swap(&place.exe);
        let alive = running.try_wait().unwrap().is_none();
        let _ = running.kill();
        let _ = running.wait();
        assert!(first.is_ok() && second.is_ok() && back.is_ok(), "{first:?} {second:?} {back:?}");
        assert!(alive, "it ran all along");
        assert_eq!(program, "newest");
        assert_eq!(aside.len(), 1, "{aside:?}");
        assert!(fs::read(&place.exe).unwrap() == fs::read(&ping).unwrap(), "the one in use came back, not the one never opened");
        assert_eq!(place.kept(), "newest");
    }

    /// The way back when the app no longer opens.
    #[test]
    fn the_script_goes_back_without_the_app() {
        let place = Place::new("script");
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools").join("previous_version.ps1");
        let run = || {
            let done = quiet(Path::new("powershell")).args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script)
                .arg("-Folder").arg(place.exe.parent().unwrap()).arg("-NoOpen").output().unwrap();
            (done.status.success(), String::from_utf8_lossy(&done.stdout).into_owned() + &String::from_utf8_lossy(&done.stderr))
        };
        let (done, said) = run();
        assert!(!done && place.program() == "old program", "nothing to go back to: {said}");
        std::thread::sleep(std::time::Duration::from_millis(30));
        install(&place.source, &place.exe, &place.cargo(Some("broken program"))).unwrap();
        let (done, said) = run();
        assert!(done, "{said}");
        assert_eq!((place.program().as_str(), place.kept().as_str()), ("old program", "broken program"));
        assert_eq!(place.set_aside().len(), 1);
        // The program itself gone: the one kept takes its place.
        fs::remove_file(&place.exe).unwrap();
        let (done, said) = run();
        assert!(done, "{said}");
        assert_eq!(place.program(), "broken program");
    }

    #[test]
    fn a_failed_build_puts_the_running_program_back_and_says_why() {
        let place = Place::new("fails");
        place.news("Break it");
        let said = install(&place.source, &place.exe, &place.cargo(None)).unwrap_err();
        assert!(said.contains("compilation a échoué") && said.contains("E0425"), "{said}");
        assert_eq!(place.program(), "old program", "the app still has its program");
        assert!(place.set_aside().is_empty(), "{:?}", place.set_aside());

        let said = install(&place.source, &place.exe, &place.top.join("no-cargo.exe")).unwrap_err();
        assert!(said.contains("cargo n'a pas démarré"), "{said}");
        assert_eq!(place.program(), "old program");
    }

    #[test]
    fn a_copy_with_work_in_progress_is_never_touched() {
        let place = Place::new("busy");
        place.news("Something new");

        run(&["switch", "-q", "-c", "claude/feature"], &place.source);
        let said = check(&place.source, "").unwrap_err();
        assert!(said.contains("claude/feature") && said.contains("main"), "{said}");
        run(&["switch", "-q", "main"], &place.source);

        fs::write(place.source.join("rust/Cargo.toml"), "[package]\nname = \"edited\"\n").unwrap();
        assert!(check(&place.source, "").unwrap_err().contains("modifiés"));
        run(&["checkout", "-q", "--", "."], &place.source);

        fs::write(place.source.join("notes.txt"), "a new file").unwrap();
        assert_eq!(check(&place.source, "").unwrap().commits.len(), 1, "a file never added is no change");
        fs::remove_file(place.source.join("notes.txt")).unwrap();

        commit(&place.source, "local.txt", "mine", "Local work");
        assert!(check(&place.source, "").unwrap_err().contains("pas sur GitHub"), "unpushed work: refused");
        assert_eq!(place.program(), "old program");
    }

    #[test]
    fn a_cargo_is_found_when_none_is_set() {
        assert_eq!(cargo(r"D:\rust\cargo.exe"), PathBuf::from(r"D:\rust\cargo.exe"));
        let found = cargo("");
        assert!(found == Path::new("cargo") || found.ends_with(r".cargo\bin\cargo.exe"), "{}", found.display());
    }
}
