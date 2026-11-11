//! The links between the Ai-telier and what it works with: Roblox Studio through
//! Rojo, GitHub, and the AI accounts. What each one says, and the steps of linking
//! a game to Studio.

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::system::quiet;

/// How long GitHub may take to answer before it counts as out of reach.
const GITHUB_WAIT: Duration = Duration::from_secs(15);

/// The steps of linking a game to Studio, in order. `state` is "done", "waiting",
/// or "manual" for the one only the player can do and see: Rojo does not say
/// whether Studio's plugin is connected to it.
pub fn studio_steps(rojo: bool, studio: bool) -> Vec<Value> {
    vec![
        json!({"label": "Rojo démarré", "state": if rojo { "done" } else { "waiting" },
               "hint": "Rojo envoie les fichiers du projet à Studio."}),
        json!({"label": "Roblox Studio ouvert", "state": if studio { "done" } else { "waiting" },
               "hint": "Ouvre Roblox Studio, puis ton jeu."}),
        json!({"label": "Studio relié au projet", "state": "manual",
               "hint": "Dans Studio : onglet Plugins, Rojo, puis Connect."}),
    ]
}

/// The steps of signing an account in. The first is "stopped" when its panel closed
/// before the end; the second is the player's, on the service's own page.
pub fn sign_in_steps(provider: &str, open: bool, connected: bool) -> Vec<Value> {
    let done = |yes: bool, otherwise: &str| if yes { "done".to_owned() } else { otherwise.to_owned() };
    let (chosen, how) = if provider == "antigravity" {
        ("Compte Google choisi", "Clique sur « Voir la fenêtre de connexion », choisis « Sign in with Google », puis ton compte dans le navigateur.")
    } else {
        ("Compte choisi dans le navigateur", "Une page s'ouvre dans ton navigateur : choisis ton compte et accepte.")
    };
    vec![
        json!({"label": "Fenêtre de connexion ouverte", "state": done(open || connected, "stopped"),
               "hint": "La fenêtre s'est fermée avant la fin : réessaie."}),
        json!({"label": chosen, "state": done(connected, "manual"), "hint": how}),
        json!({"label": "Compte connecté", "state": done(connected, "waiting"),
               "hint": "L'Ai-telier le voit tout seul, en quelques secondes."}),
    ]
}

/// Whether what the Ai-telier can check of the link is all there.
pub fn studio_ready(rojo: bool, studio: bool) -> bool {
    rojo && studio
}

/// The project's GitHub (its `origin`), and whether it answers. Never asks for a
/// password: a sign-in that would need one counts as out of reach.
pub fn github(folder: &Path) -> Value {
    let remote = quiet("git").args(["remote", "get-url", "origin"]).current_dir(folder).output()
        .ok().filter(|done| done.status.success())
        .map(|done| String::from_utf8_lossy(&done.stdout).trim().to_owned())
        .unwrap_or_default();
    if remote.is_empty() {
        return json!({"state": "none", "remote": "", "said": "Ce projet n'a pas de dépôt en ligne (pas de « origin »)."});
    }
    let shown = short_remote(&remote);
    match reaches(folder) {
        Ok(()) => json!({"state": "ok", "remote": shown, "said": format!("Relié à {shown}")}),
        Err(problem) => json!({"state": "unreachable", "remote": shown, "said": problem}),
    }
}

/// `https://github.com/owner/repo.git` as `owner/repo`; anything else as it is, without a password in it.
pub fn short_remote(remote: &str) -> String {
    let without_login = match remote.split_once("://") {
        Some((scheme, rest)) => format!("{scheme}://{}", rest.rsplit_once('@').map_or(rest, |(_, host)| host)),
        None => remote.to_owned(),
    };
    for host in ["github.com/", "github.com:"] {
        if let Some((_, path)) = without_login.split_once(host) {
            return path.trim_end_matches('/').trim_end_matches(".git").to_owned();
        }
    }
    without_login
}

fn reaches(folder: &Path) -> Result<(), String> {
    let mut child = quiet("git")
        .args(["-c", "credential.interactive=false", "ls-remote", "--quiet", "origin", "HEAD"])
        .current_dir(folder)
        // No window may ask for a password: no prompt, no sign-in page.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=10")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("git ne démarre pas : {error}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => {
                let mut said = String::new();
                if let Some(mut err) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut err, &mut said);
                }
                return Err(plain_problem(&said));
            }
            Ok(None) if started.elapsed() > GITHUB_WAIT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("GitHub ne répond pas (pas d'Internet ?)".to_owned());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(error) => return Err(error.to_string()),
        }
    }
}

/// git's complaint, in a few plain words.
fn plain_problem(said: &str) -> String {
    let lower = said.to_lowercase();
    if lower.contains("could not resolve host") || lower.contains("unable to access") && lower.contains("resolve") {
        "Pas d'Internet, ou GitHub injoignable".to_owned()
    } else if lower.contains("authentication") || lower.contains("terminal prompts disabled") || lower.contains("permission denied")
        || lower.contains("could not read username") || lower.contains("403") {
        "GitHub demande de se connecter : fais un git push une fois dans un terminal".to_owned()
    } else if lower.contains("not found") || lower.contains("does not appear to be a git repository") || lower.contains("does not exist") {
        "Ce dépôt est introuvable : vérifie son adresse".to_owned()
    } else {
        let line = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("git n'a pas pu joindre le dépôt");
        crate::system::head(line, 160).to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::git;

    #[test]
    fn the_studio_steps_follow_what_is_seen() {
        let states = |rojo, studio| studio_steps(rojo, studio).iter().map(|s| s["state"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(states(false, false), ["waiting", "waiting", "manual"]);
        assert_eq!(states(true, false), ["done", "waiting", "manual"]);
        assert_eq!(states(true, true), ["done", "done", "manual"], "the plugin's click is never guessed");
        assert!(studio_steps(true, true).iter().all(|s| !s["hint"].as_str().unwrap().is_empty()));
        assert!(!studio_ready(true, false) && !studio_ready(false, true) && studio_ready(true, true));
    }

    #[test]
    fn the_sign_in_steps_follow_the_panel_and_the_account() {
        let states = |provider, open, connected| sign_in_steps(provider, open, connected).iter()
            .map(|s| s["state"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(states("claude", true, false), ["done", "manual", "waiting"]);
        assert_eq!(states("claude", false, false), ["stopped", "manual", "waiting"], "closed before the end");
        assert_eq!(states("claude", false, true), ["done", "done", "done"], "Claude's panel closes once signed in");
        assert_eq!(states("antigravity", true, true), ["done", "done", "done"]);
        assert!(sign_in_steps("antigravity", true, false)[1]["hint"].as_str().unwrap().contains("Sign in with Google"));
        assert!(sign_in_steps("claude", true, false)[1]["hint"].as_str().unwrap().contains("navigateur"));
        for provider in ["claude", "antigravity"] {
            assert!(sign_in_steps(provider, true, false).iter().all(|s| !s["hint"].as_str().unwrap().is_empty()));
        }
    }

    #[test]
    fn a_remote_is_shown_short_and_without_its_password() {
        assert_eq!(short_remote("https://github.com/GoTenTen/AI-telier.git"), "GoTenTen/AI-telier");
        assert_eq!(short_remote("git@github.com:GoTenTen/LaMenace.git"), "GoTenTen/LaMenace");
        assert_eq!(short_remote("https://user:secret-token@github.com/a/b"), "a/b");
        assert_eq!(short_remote("https://user:secret-token@example.org/a/b.git"), "https://example.org/a/b.git");
        assert_eq!(short_remote(r"C:\repos\game.git"), r"C:\repos\game.git");
    }

    #[test]
    fn github_says_none_ok_or_out_of_reach() {
        let top = std::env::temp_dir().join(format!("atelier-links-{}", crate::system::random_id()));
        let (work, shared) = (top.join("work"), top.join("shared.git"));
        std::fs::create_dir_all(&work).unwrap();
        git(&["init", "-q", "--bare", &shared.to_string_lossy()], &top).unwrap();
        git(&["init", "-q", "-b", "main"], &work).unwrap();
        assert_eq!(github(&work)["state"], "none");

        git(&["remote", "add", "origin", &shared.to_string_lossy()], &work).unwrap();
        let reached = github(&work);
        assert_eq!(reached["state"], "ok", "{reached}");

        git(&["remote", "set-url", "origin", &top.join("gone.git").to_string_lossy()], &work).unwrap();
        let lost = github(&work);
        assert_eq!(lost["state"], "unreachable", "{lost}");
        assert!(!lost["said"].as_str().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn gits_complaints_read_plainly() {
        assert!(plain_problem("fatal: unable to access 'https://github.com/a/b/': Could not resolve host: github.com").contains("Internet"));
        assert!(plain_problem("fatal: could not read Username for 'https://github.com': terminal prompts disabled").contains("se connecter"));
        assert!(plain_problem("remote: Repository not found.\nfatal: repository 'x' not found").contains("introuvable"));
        assert_eq!(plain_problem("\n  something else\n"), "something else");
    }
}
