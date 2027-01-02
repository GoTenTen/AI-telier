//! The real window, without opening one: clicks and keys go through egui as a
//! player's would, on a real Atelier with stand-ins for the programs it starts.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use atelier::atelier::{Atelier, Options};
use atelier::config::{self, Paths};
use atelier::system::{git, random_id};
use atelier::ui::App;
use eframe::egui;
use egui_kittest::Harness;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};

/// The finished lines of a log the fakes are still writing: one caught halfway
/// through a line would otherwise fail the test at random.
fn json_lines(path: impl AsRef<std::path::Path>) -> Vec<Value> {
    fs::read_to_string(path).unwrap_or_default().split_inclusive('\n')
        .filter(|line| line.ends_with('\n')).map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn fake_cli() -> PathBuf {
    example("fake_cli")
}

fn example(name: &str) -> PathBuf {
    let test_exe = std::env::current_exe().unwrap();
    test_exe.parent().unwrap().parent().unwrap().join("examples").join(format!("{name}.exe"))
}

struct World {
    top: PathBuf,
    repo: PathBuf,
    atelier: Arc<Atelier>,
    cli_log: PathBuf,
    /// Whether the fake Roblox Studio is open.
    studio: Arc<std::sync::atomic::AtomicBool>,
}

impl World {
    fn new() -> Self {
        Self::made(false, "none")
    }

    /// Blender is on this PC: a stand-in that answers like its add-on.
    fn blender() -> Self {
        Self::made(false, "fake")
    }

    /// A blender.exe that is not a program.
    fn broken_blender() -> Self {
        Self::made(false, "broken")
    }

    /// Demo is a Roblox game, served by a stand-in for Rojo that just waits.
    fn roblox() -> Self {
        Self::made(true, "none")
    }

    fn made(roblox: bool, blender: &str) -> Self {
        Self::made_slow(roblox, blender, Duration::ZERO)
    }

    /// Asking Rojo and Studio takes `slow` each time, as it can on a real PC.
    fn made_slow(roblox: bool, blender: &str, slow: Duration) -> Self {
        let top = std::env::temp_dir().join(format!("atelier-window-{}", random_id()));
        let repo = top.join("repo");
        fs::create_dir_all(&repo).unwrap();
        for args in [vec!["init", "-q", "-b", "main"], vec!["config", "user.name", "T"], vec!["config", "user.email", "t@t"]] {
            git(&args, &repo).unwrap();
        }
        fs::write(repo.join("readme.txt"), "hello").unwrap();
        git(&["add", "-A"], &repo).unwrap();
        git(&["commit", "-q", "-m", "start"], &repo).unwrap();
        let paths = Paths::under(&top.join("home"));
        let mut stored = json!({"projects": {"Demo": {"path": repo.to_string_lossy(), "test": null}},
                                "claude": fake_cli().to_string_lossy(), "antigravity": "C:/nowhere/agy.exe",
                                // Side by side, as most of these tests look at them; the roulette has its own.
                                "settings": {"layout": "grid"},
                                "blender": match blender { "fake" => example("fake_blender"), "broken" => top.join("blender.exe"), _ => PathBuf::from("C:/nowhere/blender.exe") }.to_string_lossy()});
        if blender == "broken" {
            fs::write(top.join("blender.exe"), "not a program").unwrap();
        }
        if roblox {
            stored["projects"]["Demo"]["serve"] = json!(["cmd.exe", "/c", "ping -n 120 127.0.0.1 >nul"]);
        }
        let studio = Arc::new(std::sync::atomic::AtomicBool::new(false));
        config::write(&paths.data.join("config.json"), &stored).unwrap();
        let cli_log = top.join("cli.jsonl");
        // SAFETY: these tests run one at a time (one_at_a_time).
        unsafe { std::env::set_var("FAKE_CLI_LOG", &cli_log) };
        let options = Options {
            opencode: Some(vec!["no-opencode-here".to_owned()]),
            helper: Some(Arc::new(|_: &str| Ok(String::new()))),
            rojo_answers: Arc::new(move || { std::thread::sleep(slow); false }),
            studio_open: { let studio = studio.clone(); Arc::new(move || { std::thread::sleep(slow); studio.load(std::sync::atomic::Ordering::SeqCst) }) },
            // Not there, unless a test builds it.
            exe: top.join("built/rust/target/release/Ai-telier.exe"),
            mission_settings: None,
            sound: Arc::new(|_, _| {}),
            clipboard: Arc::new(atelier::view::Copied::default),
            microphone: Arc::new(|stop, heard| { while !stop.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); } heard.lock().unwrap().extend(vec![100i16; 16000]); Ok(()) }),
            blender_port: std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(),
            titler: Some(std::sync::Arc::new(|_: &str| Err("no titles in tests".to_owned()))),
        };
        let atelier = Atelier::new(paths, options);
        Self { top, repo, atelier, cli_log, studio }
    }

    fn window(&self) -> Harness<'static, App> {
        let app = App::new(self.atelier.clone(), None);
        Harness::builder().with_size(egui::vec2(1400.0, 1100.0)).build_ui_state(
            |ui, app: &mut App| {
                app.tick(ui.ctx());
                app.draw(ui);
            },
            app,
        )
    }

    fn cli_runs(&self) -> Vec<Value> {
        json_lines(&self.cli_log)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.atelier.shutdown();
        let _ = fs::remove_dir_all(&self.top);
    }
}

fn frames(window: &mut Harness<'_, App>) {
    for _ in 0..4 {
        window.step();
    }
}

/// The page of what the plans and this PC use, from the foot of the bar.
fn open_consumption(window: &mut Harness<'_, App>) {
    if window.query_by_label("Voir tout le détail").is_none() {
        window.get_by_label("Consommation").click();
    }
    wait_for(window, "the plans unfolded", |w| w.query_by_label("Voir tout le détail").is_some());
    turned(window);
    window.get_by_label("Voir tout le détail").click();
    frames(window);
}

/// Opens a subject of the settings, from its tile.
fn settings(window: &mut Harness<'_, App>, subject: &str) {
    click(window, "Paramètres");
    click(window, &format!("Réglages : {subject}"));
    frames(window);
}

/// The menu of what can be done with a session.
const ACTIONS: &str = "Actions de la session";

fn click(window: &mut Harness<'_, App>, label: &str) {
    // What the bar keeps folded: unfolded first.
    if window.query_by_label(label).is_none() {
        let behind = match label {
            "Session libre" | "Nouveau super agent" | "Nouvel agent local" => Some("Autres façons de commencer"),
            "Ajouter un compte" => Some("Réglages des sessions"),
            "Voir le terminal" | "Voir le chat" | "Changements" | "Pause" | "Supprimer" | "Fermer" => Some(ACTIONS),
            _ => None,
        };
        if let Some(behind) = behind {
            window.get_by_label(behind).click();
            frames(window);
        }
    }
    window.get_by_label(label).click();
    frames(window);
}

/// Steps the window until something shows in it: what the background reads comes a moment later.
fn wait_for(window: &mut Harness<'_, App>, what: &str, check: impl Fn(&Harness<'_, App>) -> bool) {
    for _ in 0..200 {
        window.step();
        if check(window) {
            frames(window);
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("never showed: {what}");
}

fn wait_until(window: &mut Harness<'_, App>, what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        window.step();
        if check() {
            frames(window);
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("never happened: {what}");
}

#[test]
fn it_opens_with_nothing_running() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_by_label_contains("Rien d'ouvert").is_some());
    assert!(window.query_by_label("Projet : Demo").is_some(), "the current project");
    assert_eq!(world.atelier.backend.kind(), "off", "the model waits to be asked");
    click(&mut window, "Modèle local");
    assert!(window.query_by_label("Lancer le modèle").is_some());
    assert!(window.query_by_label("Vitesse : 0.0 tok/s").is_some(), "not -0.0");
}

#[test]
fn a_new_task_starts_from_its_dialog() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Nouvelle tâche");
    assert!(window.query_by_label_contains("avancent en même temps").is_some());
    window.get_by_role(Role::MultilineTextInput).focus();
    frames(&mut window);
    window.get_by_role(Role::MultilineTextInput).type_text("Fix the shop");
    frames(&mut window);
    click(&mut window, "Lancer");
    wait_until(&mut window, "the session to start", || !world.cli_runs().is_empty());
    let run = world.cli_runs()[0].clone();
    assert_eq!(run["argv"].as_array().unwrap().last().unwrap(), "Fix the shop");
    assert!(run["cwd"].as_str().unwrap().ends_with("tache-1"));
    assert!(git(&["branch", "--list", "atelier/*"], &world.repo).unwrap().contains("atelier/"));
    wait_until(&mut window, "its panel to appear", || !world.atelier.terminals().is_empty());
    frames(&mut window);
    click(&mut window, ACTIONS);
    assert!(window.query_by_label("Changements").is_some());
    assert!(window.query_by_label("Pause").is_some());
    click(&mut window, "Pause");
    assert!(world.atelier.terminals().is_empty(), "the session closes");
    frames(&mut window);
    assert!(window.query_by_label_contains("en pause").is_some(), "the task is still listed");
}

#[test]
fn cancelling_a_dialog_does_nothing() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Nouvelle tâche");
    click(&mut window, "Annuler");
    frames(&mut window);
    assert!(window.query_by_label_contains("avancent en même temps").is_none());
    assert_eq!(world.cli_runs().len(), 0);
}

#[test]
fn a_new_agent_says_so_when_the_model_is_off() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Nouvel agent local");
    window.get_by_role(Role::MultilineTextInput).focus();
    frames(&mut window);
    window.get_by_role(Role::MultilineTextInput).type_text("A small thing");
    frames(&mut window);
    click(&mut window, "Lancer");
    // The refusal comes back from a background thread.
    for _ in 0..100 {
        window.step();
        if window.query_by_label_contains("modèle local est arrêté").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(window.query_by_label_contains("modèle local est arrêté").is_some());
    assert!(world.atelier.agents().is_empty());
}

#[test]
fn a_session_libre_and_a_missing_program() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.change_setting("account", "antigravity").unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Session libre");
    assert!(window.query_by_label_contains("Antigravity n'est pas installé").is_some(), "said in the window");
    world.atelier.change_setting("account", "claude").unwrap();
    frames(&mut window);
    window.step();
    std::thread::sleep(Duration::from_millis(1100)); // the window reads the state every second
    frames(&mut window);
    click(&mut window, "Session libre");
    wait_until(&mut window, "the session", || !world.cli_runs().is_empty());
    assert!(world.cli_runs()[0]["cwd"].as_str().unwrap().ends_with("conductor"));
    click(&mut window, "Fermer");
    assert!(world.atelier.terminals().is_empty());
}

#[test]
fn a_session_libre_closed_waits_paused_with_its_name_and_comes_back() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Session libre");
    wait_until(&mut window, "the session", || !world.cli_runs().is_empty());
    click(&mut window, "Fermer");
    wait_for(&mut window, "the paused session", |w| w.query_by_label("Sessions libres en pause").is_some());
    assert!(world.atelier.terminals().is_empty(), "its program stopped");

    // A click takes it back.
    window.get_all_by_label("Session libre 1").next().expect("listed by its name").click();
    wait_until(&mut window, "the session again", || world.cli_runs().len() >= 2);
    wait_for(&mut window, "nothing paused", |w| w.query_by_label("Sessions libres en pause").is_none());
    assert_eq!(world.atelier.terminals().len(), 1);

    // A right click names it.
    window.get_all_by_label("Session libre 1").next().unwrap().click_secondary();
    frames(&mut window);
    click(&mut window, "Renommer…");
    let field = window.get_by_label("Nom de la session");
    field.focus();
    field.type_text(" et ses notes");
    frames(&mut window);
    click(&mut window, "Renommer");
    assert_eq!(world.atelier.state()["free_sessions"][0]["name"], "Session libre 1 et ses notes");
    wait_for(&mut window, "the new name", |w| w.query_all_by_label("Session libre 1 et ses notes").next().is_some());

    // Taken off the list: its session ends.
    window.get_all_by_label("Session libre 1 et ses notes").next().unwrap().click_secondary();
    frames(&mut window);
    click(&mut window, "Retirer de la liste");
    assert!(world.atelier.state()["free_sessions"].as_array().unwrap().is_empty());
    wait_until(&mut window, "its panel gone", || world.atelier.terminals().is_empty());
}

#[test]
fn the_keyboard_reaches_a_real_terminal() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Terminal");
    let terminal = world.atelier.terminals()[0].clone();
    wait_until(&mut window, "its prompt", || terminal.screen_text().contains('$'));
    window.event(egui::Event::Text("echo typed-in-window-$((40+2))".to_owned()));
    window.step();
    window.key_press(egui::Key::Enter);
    wait_until(&mut window, "the command's output", || terminal.screen_text().contains("typed-in-window-42"));
    // Bash takes a paste as one block: it waits for Enter, as in any terminal.
    window.event(egui::Event::Paste("echo pasted-text".to_owned()));
    window.step();
    window.key_press(egui::Key::Enter);
    wait_until(&mut window, "the pasted command's output", || {
        let screen = terminal.screen_text();
        screen.lines().any(|line| line.trim() == "pasted-text")
    });
    assert!(terminal.alive());
    window.event(egui::Event::Text("exit".to_owned()));
    window.step();
    window.key_press(egui::Key::Enter);
    wait_until(&mut window, "the shell's end", || !terminal.alive());
}

#[test]
fn accounts_from_the_window() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Ajouter un compte");
    assert!(window.query_by_label_contains("Ceci crée un compte Claude").is_some(), "says which, before anything");
    click(&mut window, "Google (Antigravity)");
    assert!(window.query_by_label_contains("qu'un seul compte Google").is_some());
    assert!(window.query_by_label("Créer le compte Claude").is_none(), "nothing to create there");
    click(&mut window, "Claude");
    window.get_by_role(Role::TextInput).focus();
    frames(&mut window);
    window.get_by_role(Role::TextInput).type_text("Mon second");
    frames(&mut window);
    click(&mut window, "Créer le compte Claude");
    assert_eq!(world.atelier.accounts().len(), 3);
    assert_eq!(world.atelier.accounts()[2].name, "Mon second");
}

#[test]
fn removing_a_project_asks_first_and_leaves_its_folder() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    click(&mut window, "Retirer");
    assert!(window.query_by_label_contains("Son dossier n'est pas touché").is_some());
    click(&mut window, "Annuler");
    assert!(world.atelier.active_project().is_some(), "still there");
    click(&mut window, "Retirer");
    click(&mut window, "Oui");
    wait_until(&mut window, "the project to go", || world.atelier.active_project().is_none());
    assert!(world.repo.join("readme.txt").is_file());
}

#[test]
fn a_folder_without_git_is_only_prepared_after_asking() {
    let _guard = one_at_a_time();
    let world = World::new();
    let plain = world.top.join("plain");
    fs::create_dir_all(&plain).unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    click(&mut window, "Ajouter un dossier");
    let inputs = window.get_all_by_role(Role::TextInput).collect::<Vec<_>>();
    inputs[0].focus();
    drop(inputs);
    frames(&mut window);
    window.get_all_by_role(Role::TextInput).next().unwrap().type_text(&plain.to_string_lossy());
    frames(&mut window);
    click(&mut window, "Ajouter");
    assert!(window.query_by_label_contains("Le préparer ?").is_some());
    assert!(!plain.join(".git").exists(), "nothing before the answer");
    click(&mut window, "Oui, le préparer");
    assert!(plain.join(".git").exists());
    assert_eq!(world.atelier.active_project().as_deref(), Some("plain"), "named after its folder, and current");
}

#[test]
fn super_agents_sit_between_the_sessions_and_the_local_agents() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_by_label("Ai-telier").is_some(), "the new name");
    assert!(window.query_by_label("Super agents").is_none(), "their settings are not in the bar");
    settings(&mut window, "Agents");
    let place = |window: &Harness<'_, App>, label: &str| window.get_by_label(label).rect();
    let (supers, agents) = (place(&window, "Super agents"), place(&window, "Agents locaux"));
    assert!(supers.right() < agents.left() && (supers.top() - agents.top()).abs() < 1.0, "side by side: {supers} {agents}");
    assert!(window.query_by_label("En cours : 0 / 2").is_some());
    assert!(window.query_by_label_contains("Pas de chef").is_some(), "says it before anyone needs one");
}

#[test]
fn a_mission_starts_from_its_dialog() {
    let _guard = one_at_a_time();
    let world = World::new();
    let paths = Paths::under(&world.top.join("home"));
    let mut stored = world.atelier.config();
    stored["antigravity"] = json!(fake_cli().to_string_lossy());
    config::write(&paths.data.join("config.json"), &stored).unwrap();
    let options = Options {
        opencode: Some(vec!["no-opencode-here".to_owned()]),
        helper: Some(Arc::new(|_: &str| Ok(String::new()))),
        rojo_answers: Arc::new(|| false),
        studio_open: Arc::new(|| false),
        exe: PathBuf::from(r"C:\fake\Ai-telier.exe"),
        mission_settings: None,
            sound: Arc::new(|_, _| {}),
            clipboard: Arc::new(atelier::view::Copied::default),
            microphone: Arc::new(|stop, heard| { while !stop.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); } heard.lock().unwrap().extend(vec![100i16; 16000]); Ok(()) }),
            blender_port: std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(),
            titler: Some(std::sync::Arc::new(|_: &str| Err("no titles in tests".to_owned()))),
    };
    let atelier = Atelier::new(paths, options);
    let app = App::new(atelier.clone(), None);
    let mut window = Harness::builder().with_size(egui::vec2(1400.0, 1100.0)).build_ui_state(
        |ui, app: &mut App| {
            app.tick(ui.ctx());
            app.draw(ui);
        },
        app,
    );
    frames(&mut window);
    click(&mut window, "Nouveau super agent");
    assert!(window.query_by_label_contains("un seul compte rendu").is_some(), "open at once, its branches read meanwhile");
    assert!(window.query_by_label("Partir de la branche").is_some(), "says where it starts from");
    wait_for(&mut window, "the open branch by default", |w| w.get_all_by_role(Role::ComboBox).any(|n| n.value().as_deref() == Some("main")));
    click(&mut window, "Annuler");
    assert_eq!(world.cli_runs().len(), 0, "cancelling starts nothing");
    click(&mut window, "Nouveau super agent");
    wait_for(&mut window, "its branches", |w| w.query_by_label_contains("Lecture des branches").is_none());
    window.get_by_role(Role::MultilineTextInput).focus();
    frames(&mut window);
    window.get_by_role(Role::MultilineTextInput).type_text("Build the shop");
    frames(&mut window);
    click(&mut window, "Lancer");
    wait_until(&mut window, "the super agent", || !world.cli_runs().is_empty());
    assert!(world.cli_runs()[0]["argv"].to_string().contains("--settings"), "under a mission's rules");
    wait_until(&mut window, "its panel", || !atelier.terminals().is_empty());
    std::thread::sleep(Duration::from_millis(1100)); // the window reads the state every second
    frames(&mut window);
    assert_eq!(atelier.supers_running(), 1);
    assert!(window.query_all_by_label("Build the shop").count() >= 1, "in the list, whatever the page");
    assert!(window.query_all_by_label("Super agent").count() >= 1, "marked as a mission");
    assert!(window.query_by_label("Chef d'orchestre").is_none(), "not as a chief");
    settings(&mut window, "Agents");
    assert!(window.query_by_label("En cours : 1 / 2").is_some());
    assert!(window.query_all_by_label("Build the shop").count() >= 1 && window.query_all_by_label("Super agent").count() >= 1, "marked in the list");
    atelier.shutdown();
}

#[test]
fn the_processor_shows_on_the_page_of_the_plans() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_by_label_contains("Processeur").is_none(), "no figure before there is one");
    world.atelier.read_processor();
    std::thread::sleep(Duration::from_millis(300));
    world.atelier.read_processor();
    std::thread::sleep(Duration::from_millis(1100)); // the window reads the state every second
    frames(&mut window);
    open_consumption(&mut window);
    assert!(window.get_by_label_contains("Processeur").rect().min.x > 280.0, "on the page, no longer in the bar");
    assert!(window.query_by_label_contains(" %").is_some());
}

#[test]
fn the_session_says_when_it_starts_again() {
    let _guard = one_at_a_time();
    let world = World::new();
    fs::write(format!("{}.usage", world.cli_log.display()), "x").unwrap();
    let mut window = world.window();
    world.atelier.read_usage();
    assert!(world.atelier.usage_info().is_some(), "the plan's figures");
    std::thread::sleep(Duration::from_millis(1100)); // the window reads the state every second
    frames(&mut window);
    open_consumption(&mut window);
    let session = window.get_by_label("5 heures").rect();
    let again = window.get_by_label("Repart à 23:00").rect();
    assert!(again.top() > session.bottom() && (again.left() - session.left()).abs() < 2.0, "under the session's figures");
    assert!(window.query_by_label("Relire les chiffres").is_some(), "to read them again");
    assert!(window.query_by_label_contains("Repart à 20:00").is_none() && window.query_by_label_contains("Repart demain").is_none(), "the week says its day");
    world.atelier.shutdown();
}

#[test]
fn claude_s_skills_are_listed_and_turned_on_and_off_from_the_settings() {
    let _guard = one_at_a_time();
    let world = World::new();
    let home = world.atelier.paths.claude_home.clone();
    let skill = |folder: PathBuf, head: &str| {
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("SKILL.md"), head).unwrap();
    };
    skill(home.join("skills").join("graph"), "---\nname: graphify\ndescription: A map of the code, read first\n---\n");
    skill(home.join("skills").join("synced").join("b").join("docx"), "---\nname: docx\ndescription: Word files\n---\n");
    let mut window = world.window();
    frames(&mut window);
    settings(&mut window, "Skills");
    click(&mut window, "Skills de Claude et d'Antigravity (2)");
    assert_eq!(window.query_all_by_label("Les tiens, pour tous les projets").count(), 2, "Claude Code's and Antigravity's");
    assert!(window.query_by_label("Du compte Claude").is_some());
    assert!(window.query_by_label("A map of the code, read first").is_some(), "what it is for");
    assert!(window.query_by_label("Skill : docx").is_none() && window.query_by_label("docx").is_some(), "the account's: shown, no switch");

    click(&mut window, "Skill : graphify");
    assert!(!home.join("skills").join("graph").exists() && home.join("skills-off").join("graph").join("SKILL.md").exists(), "put aside, not deleted");
    frames(&mut window);
    assert!(world.atelier.skills().iter().any(|s| s.name == "graphify" && !s.on), "read again as off");
    click(&mut window, "Skill : graphify");
    assert!(home.join("skills").join("graph").join("SKILL.md").exists(), "back");
    assert!(home.join("skills").join("synced").join("b").join("docx").exists(), "the account's untouched");

    // Copied for Antigravity, adapted, and listed there.
    assert!(window.query_by_label("Copier vers Antigravity : docx").is_none(), "the account's stay Claude's");
    click(&mut window, "Copier vers Antigravity : graphify");
    let copy = world.atelier.paths.gemini_home.join("config").join("skills").join("graph").join("SKILL.md");
    assert_eq!(fs::read_to_string(&copy).unwrap(), "---
name: graph
description: \"A map of the code, read first\"
---
");
    assert!(window.query_by_label_contains("est copié pour Antigravity").is_some(), "says so");
    assert!(window.query_by_label("Skill Antigravity : graph").is_some(), "listed with Antigravity's");
    assert!(window.query_by_label("déjà dans Antigravity").is_some() && window.query_by_label("Copier vers Antigravity : graphify").is_none(), "not twice");
    click(&mut window, "Skill Antigravity : graph");
    assert!(world.atelier.paths.gemini_home.join("config").join("skills-off").join("graph").join("SKILL.md").exists(), "put aside the same way");

    // A project's own skills, in their own group.
    let repo = PathBuf::from(world.atelier.config()["projects"]["Demo"]["path"].as_str().unwrap());
    skill(repo.join(".claude").join("skills").join("luau"), "---\nname: luau-style\n---\n");
    click(&mut window, "Fermer");
    wait_for(&mut window, "them counted again", |w| w.query_by_label("Skills de Claude et d'Antigravity (4)").is_some());
    click(&mut window, "Skills de Claude et d'Antigravity (4)");
    assert!(window.query_by_label("Du projet Demo").is_some() && window.query_by_label("Skill : luau-style").is_some());
    world.atelier.shutdown();
}

#[test]
fn signing_in_and_out_from_the_settings() {
    let _guard = one_at_a_time();
    let world = World::new();
    let account = world.atelier.add_account("Second Claude", "claude").unwrap();
    let marker = account.home.as_ref().unwrap().join("signed-in");
    let mut window = world.window();
    frames(&mut window);
    settings(&mut window, "Comptes");
    wait_until(&mut window, "the accounts' state", || world.atelier.logins().iter().all(|(_, login)| !login.is_null()));
    assert!(window.query_by_label("Se déconnecter de Second Claude").is_none());
    click(&mut window, "Se connecter à Second Claude");
    wait_until(&mut window, "the login", || marker.exists());
    assert_eq!(world.atelier.terminals()[0].spec.kind, "login");
    wait_until(&mut window, "its end", || !world.atelier.terminals()[0].alive());
    // The card follows it, and says when the account is in.
    wait_for(&mut window, "signed in", |w| w.query_by_label("Second Claude est connecté").is_some());
    window.get_by_label("Compte : someone@example.test");
    window.get_by_label("Compte connecté : fait");
    window.get_by_label("3/3");
    click(&mut window, "C'est fait");
    assert!(window.query_by_label_contains("Connexion du compte").is_none(), "closed");
    assert!(window.query_by_label_contains("Connecté : someone@example.test").is_some());

    // Asked first, and a no changes nothing.
    world.atelier.close_terminal(&world.atelier.terminals()[0].id.clone());
    frames(&mut window);
    click(&mut window, "Se déconnecter de Second Claude");
    assert!(window.query_by_label_contains("Te déconnecter de Second Claude").is_some());
    click(&mut window, "Annuler");
    assert!(marker.exists());
    click(&mut window, "Se déconnecter de Second Claude");
    click(&mut window, "Oui");
    wait_until(&mut window, "the logout", || !marker.exists());
    wait_until(&mut window, "the button to change back", || world.atelier.logins().iter().any(|(a, login)| a.id == account.id && login["connected"] == false));
    frames(&mut window);
    assert!(window.query_by_label("Se connecter à Second Claude").is_some());
}

#[test]
fn the_main_accounts_warn_that_it_is_for_the_whole_pc() {
    let _guard = one_at_a_time();
    let world = World::new();
    fs::write(format!("{}.signed-in", world.cli_log.display()), "x").unwrap();
    let mut window = world.window();
    frames(&mut window);
    settings(&mut window, "Comptes");
    wait_until(&mut window, "the accounts' state", || world.atelier.logins().iter().any(|(a, login)| a.id == "claude" && login["connected"] == true));
    frames(&mut window);
    click(&mut window, "Se déconnecter de Claude Code");
    assert!(window.query_by_label_contains("partout sur ce PC").is_some());
    click(&mut window, "Annuler");
    assert!(world.top.join("cli.jsonl.signed-in").exists());
}

#[test]
fn antigravitys_model_effort_and_quota_in_the_side_panel() {
    let _guard = one_at_a_time();
    let world = World::new();
    let paths = Paths::under(&world.top.join("home"));
    let mut stored = world.atelier.config();
    stored["antigravity"] = json!(fake_cli().to_string_lossy());
    config::write(&paths.data.join("config.json"), &stored).unwrap();
    let options = Options {
        opencode: Some(vec!["no-opencode-here".to_owned()]),
        helper: Some(Arc::new(|_: &str| Ok(String::new()))),
        rojo_answers: Arc::new(|| false),
        studio_open: Arc::new(|| false),
        exe: PathBuf::from(r"C:\fake\Ai-telier.exe"),
        mission_settings: None,
            sound: Arc::new(|_, _| {}),
            clipboard: Arc::new(atelier::view::Copied::default),
            microphone: Arc::new(|stop, heard| { while !stop.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); } heard.lock().unwrap().extend(vec![100i16; 16000]); Ok(()) }),
            blender_port: std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(),
            titler: Some(std::sync::Arc::new(|_: &str| Err("no titles in tests".to_owned()))),
    };
    let atelier = Atelier::new(paths, options);
    atelier.refresh_models();
    fs::write(format!("{}.agy", world.cli_log.display()), "x").unwrap();
    atelier.refresh_logins();
    let app = App::new(atelier.clone(), None);
    let mut window = Harness::builder().with_size(egui::vec2(1400.0, 1100.0)).build_ui_state(
        |ui, app: &mut App| {
            app.tick(ui.ctx());
            app.draw(ui);
        },
        app,
    );
    frames(&mut window);
    open_consumption(&mut window);
    assert!(window.query_by_label("Antigravity · Claude/GPT").is_none(), "not used, so not shown");
    click(&mut window, "Antigravity · Gemini");
    frames(&mut window);
    let (short, week) = (window.get_by_label("5 heures").rect(), window.get_by_label("Semaine").rect());
    assert!(short.left() < week.left(), "the short window first");
    // Each says when it starts again, on this PC's clock.
    let today = atelier::system::local_day();
    let (day, hour, minute) = atelier::system::utc_to_local([2026, 11, 7, 3, 55, 33]).unwrap();
    let five = if day == today { format!("Repart à {hour}:{minute:02}") } else { format!("Repart demain à {hour}:{minute:02}") };
    let (day, hour, minute) = atelier::system::utc_to_local([2026, 11, 13, 22, 55, 33]).unwrap();
    let seven = if day == today { format!("Repart à {hour}:{minute:02}") } else { format!("Repart le {day} à {hour}:{minute:02}") };
    for (name, percent, again) in [(short, "75 %", &five), (week, "20 %", &seven)] {
        assert!((window.get_by_label(percent).rect().center().y - name.center().y).abs() < 6.0, "{percent} on its line");
        assert!((window.get_by_label(again).rect().left() - name.left()).abs() < 2.0, "{again} under it");
    }

    // The model first, then its effort: the id says both.
    atelier.change_setting("agy_model", "gemini-3.8-flash-medium").unwrap();
    std::thread::sleep(Duration::from_millis(1100)); // the window reads the state every second
    frames(&mut window);
    settings(&mut window, "Agents");
    let shown: Vec<String> = window.get_all_by_role(Role::ComboBox).filter_map(|n| n.value()).collect();
    assert!(shown.iter().any(|v| v == "Gemini 3.8 Flash"), "{shown:?}");
    assert!(shown.iter().any(|v| v == "moyen"), "its effort: {shown:?}");
    atelier.shutdown();
}

#[test]
fn an_added_account_says_what_it_is_and_can_be_removed_from_the_settings() {
    let _guard = one_at_a_time();
    let world = World::new();
    let account = world.atelier.add_account("Second", "claude").unwrap();
    let mut window = world.window();
    frames(&mut window);
    settings(&mut window, "Comptes");
    wait_until(&mut window, "the accounts' state", || world.atelier.logins().iter().all(|(_, login)| !login.is_null()));
    assert!(window.query_by_label("Compte Claude").is_some());
    assert!(window.query_by_label_contains("Pour en changer").is_some(), "how to change of Google account");
    assert!(window.query_by_label("Retirer Claude Code").is_none(), "the main ones stay");
    click(&mut window, "Retirer Second");
    assert!(world.atelier.accounts().iter().any(|a| a.id == account.id), "asked first");
    click(&mut window, "Oui");
    wait_until(&mut window, "the account to go", || !world.atelier.accounts().iter().any(|a| a.id == account.id));
    assert!(!account.home.unwrap().exists());
}

/// The accounts read in the background move a button when they arrive: waits for it to stay put.
fn settle(window: &mut Harness<'_, App>, label: &str) {
    let mut place = window.get_by_label(label).rect();
    let mut still = Instant::now();
    while still.elapsed() < Duration::from_millis(1500) {
        window.step();
        let now = window.get_by_label(label).rect();
        if now != place {
            place = now;
            still = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn listening_window(world: &World, heard: Arc<Mutex<Vec<(atelier::sounds::Sound, u8)>>>) -> (Arc<Atelier>, Harness<'static, App>) {
    let paths = Paths::under(&world.top.join("home"));
    let mut stored = world.atelier.config();
    stored["antigravity"] = json!(fake_cli().to_string_lossy());
    config::write(&paths.data.join("config.json"), &stored).unwrap();
    let options = Options {
        opencode: Some(vec!["no-opencode-here".to_owned()]),
        helper: Some(Arc::new(|_: &str| Ok(String::new()))),
        rojo_answers: Arc::new(|| false),
        studio_open: Arc::new(|| false),
        exe: PathBuf::from(r"C:\fake\Ai-telier.exe"),
        mission_settings: None,
        sound: Arc::new(move |sound, volume| heard.lock().unwrap().push((sound, volume))),
        clipboard: Arc::new(atelier::view::Copied::default),
        microphone: Arc::new(|stop, heard| { while !stop.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); } heard.lock().unwrap().extend(vec![100i16; 16000]); Ok(()) }),
        blender_port: std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(),
        titler: Some(std::sync::Arc::new(|_: &str| Err("no titles in tests".to_owned()))),
    };
    let atelier = Atelier::new(paths, options);
    let app = App::new(atelier.clone(), None);
    let window = Harness::builder().with_size(egui::vec2(1400.0, 1000.0)).build_ui_state(
        |ui, app: &mut App| {
            app.tick(ui.ctx());
            app.draw(ui);
        },
        app,
    );
    (atelier, window)
}

#[test]
fn antigravity_updates_from_its_account_card() {
    let _guard = one_at_a_time();
    let world = World::new();
    let (atelier, mut window) = listening_window(&world, Arc::new(Mutex::new(Vec::new())));
    let updates = PathBuf::from(format!("{}.updates", world.cli_log.display()));
    frames(&mut window);
    settings(&mut window, "Mises à jour");
    assert!(window.query_by_label_contains("already on the latest").is_none(), "nothing said before it ran");
    settle(&mut window, "Mettre à jour Antigravity");
    click(&mut window, "Mettre à jour Antigravity");
    wait_until(&mut window, "its answer", || atelier.agy_update_state()["ok"] == true);
    window.step();
    assert!(window.query_by_label("Antigravity est déjà à jour.").is_some(), "what it said shows on the card, in French");
    assert_eq!(fs::read_to_string(&updates).unwrap().lines().count(), 1, "one update for one click");
    assert_eq!(atelier.agy_update_state()["ok"], true);
    // Asked again while one runs: still one at a time.
    atelier.update_antigravity();
    atelier.update_antigravity();
    wait_until(&mut window, "the second answer", || atelier.agy_update_state()["running"] == false);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(fs::read_to_string(&updates).unwrap().lines().count(), 2);
    atelier.shutdown();
}

#[test]
fn claude_code_updates_from_its_account_card() {
    let _guard = one_at_a_time();
    let world = World::new();
    let (atelier, mut window) = listening_window(&world, Arc::new(Mutex::new(Vec::new())));
    let answer = format!("{}.claude-update", world.cli_log.display());
    fs::write(&answer, "Current version: 2.1.353\nChecking for updates to latest version…\nSuccessfully updated from 2.1.353 to version 2.1.358").unwrap();
    frames(&mut window);
    assert!(atelier.claude_update_state().is_null(), "never by itself");
    settings(&mut window, "Mises à jour");
    for (says, shows) in [("", "Claude Code est passé en 2.1.358."), ("Claude Code is up to date (2.1.358)", "Claude Code est déjà à jour (2.1.358).")] {
        if !says.is_empty() {
            fs::write(&answer, says).unwrap();
        }
        window.get_by_label("Mettre à jour Claude Code").scroll_to_me();
        settle(&mut window, "Mettre à jour Claude Code");
        click(&mut window, "Mettre à jour Claude Code");
        wait_for(&mut window, shows, |w| w.query_by_label_contains(shows).is_some());
    }
    let updates = fs::read_to_string(format!("{}.updates", world.cli_log.display())).unwrap();
    assert_eq!(updates.lines().count(), 2, "one update for one click");
    assert!(atelier.agy_update_state().is_null(), "Antigravity's is another");
    atelier.shutdown();
}

#[test]
fn the_button_plays_the_sounds_in_order() {
    use atelier::sounds::{ORDER, Sound};
    let _guard = one_at_a_time();
    let world = World::new();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (atelier, mut window) = listening_window(&world, heard.clone());
    frames(&mut window);
    settings(&mut window, "Sons et alertes");
    for sound in ORDER {
        assert!(window.query_by_label_contains(sound.name()).is_some(), "{}", sound.name());
    }
    window.get_by_label("Écouter les sons").scroll_to_me();
    settle(&mut window, "Écouter les sons");
    click(&mut window, "Écouter les sons");
    wait_until(&mut window, "them all", || heard.lock().unwrap().len() == 4);
    assert_eq!(*heard.lock().unwrap(), vec![(Sound::Request, 100), (Sound::Blocked, 100), (Sound::Error, 100), (Sound::Done, 100)]);
    assert!(window.query_by_label("Volume").is_some());
    assert!(window.get_all_by_role(Role::SpinButton).next().is_some() || window.get_all_by_role(Role::Slider).next().is_some(), "something to move");

    // At the volume set, and it stays set.
    heard.lock().unwrap().clear();
    atelier.change_setting("sound_volume", "35").unwrap();
    atelier.play_sound(Sound::Error);
    assert_eq!(*heard.lock().unwrap(), vec![(Sound::Error, 35)]);
    assert_eq!(atelier.config()["settings"]["sound_volume"], "35");
    for bad in ["101", "-1", "fort", ""] {
        assert!(atelier.change_setting("sound_volume", bad).is_err(), "{bad}");
    }
    atelier.shutdown();
}

#[test]
fn a_request_makes_its_sound_in_the_window() {
    use atelier::sounds::Sound;
    let _guard = one_at_a_time();
    let world = World::new();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (atelier, mut window) = listening_window(&world, heard.clone());
    frames(&mut window);
    std::thread::sleep(Duration::from_millis(1100)); // the window reads the state every second
    frames(&mut window);
    let mission = atelier.start_mission("Go", Some("Demo"), None).unwrap();
    atelier.ask_chief(mission["id"].as_str().unwrap(), "whoami", "to see").unwrap();
    wait_until(&mut window, "its sound", || heard.lock().unwrap().iter().any(|(sound, _)| *sound == Sound::Request));
    atelier.shutdown();
}

/// The icon in Windows' bar flashes when a session has finished, unless the player turned that off.
#[test]
fn the_icon_flashes_only_if_the_player_wants_it() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    let finished = |window: &mut Harness<'_, App>| {
        // It worked for a while, then went quiet.
        let terminal = world.atelier.open_free_session("claude").unwrap();
        wait_until(window, "its input line", || terminal.prompt_box().is_some());
        let now = atelier::system::now();
        *terminal.activity.lock().unwrap() = atelier::terminal::Activity { last_output: now - 10.0, seen: now - 60.0, burst: Some(now - 50.0), ..Default::default() };
        let started = std::time::Instant::now();
        let mut flashed = false;
        while started.elapsed() < Duration::from_millis(2500) {
            window.step();
            flashed |= window.output().viewport_output.values().flat_map(|v| &v.commands)
                .any(|c| matches!(c, egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational)));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(terminal.view()["waiting"], true);
        flashed
    };
    assert!(finished(&mut window), "as it always did");
    settings(&mut window, "Sons et alertes");
    click(&mut window, "Icône qui clignote");
    assert_eq!(world.atelier.config()["settings"]["flash"], "off");
    assert!(!finished(&mut window), "turned off");
    assert!(world.atelier.change_setting("flash", "maybe").is_err());
}

#[test]
fn a_request_is_allowed_for_good_from_the_window() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    world.atelier.change_setting("super_account", "claude").unwrap();
    let mission = world.atelier.start_mission("Go", Some("Demo"), None).unwrap();
    let asked = world.atelier.ask_chief(mission["id"].as_str().unwrap(), "whoami", "to see").unwrap();
    wait_for(&mut window, "the waiting request", |w| w.query_by_label_contains("demande(s) en attente du chef").is_some());
    window.get_by_label_contains("demande(s) en attente du chef").click();
    frames(&mut window);
    assert!(window.query_by_label("Demandes des super agents").is_some());
    assert!(window.query_by_label("whoami").is_some(), "its command, to read");
    click(&mut window, "Toujours autoriser…");
    assert!(window.query_by_label_contains("Toujours autorisé : Demo").is_some());
    click(&mut window, "Toujours autoriser");
    assert_eq!(world.atelier.always_allowed("Demo"), vec!["whoami"]);
    assert_ne!(world.atelier.request_status(asked["id"].as_str().unwrap()).unwrap()["status"], "waiting", "the request goes on at once");
    assert!(window.query_by_label("Retirer : whoami").is_some(), "listed, to take back");

    // Nothing to add: the button waits, and a command already listed says so.
    assert!(window.query_by_label_contains("autoriserait tout").is_none(), "no warning before anything is typed");
    click(&mut window, "Toujours autoriser");
    assert!(window.query_by_label_contains("autoriserait tout").is_none(), "an empty field does nothing");
    let field = window.get_by_label("Commande à toujours autoriser");
    field.focus();
    field.type_text("whoami --all");
    frames(&mut window);
    assert!(window.query_by_label_contains("déjà dans la liste").is_some());
    click(&mut window, "Toujours autoriser");
    assert_eq!(world.atelier.always_allowed("Demo"), vec!["whoami"], "nothing added twice");
    click(&mut window, "Fermer");
    settings(&mut window, "Agents");
    // Further down the page than the window is tall.
    window.get_by_label("Leurs demandes").scroll_to_me();
    for _ in 0..40 { window.step(); }
    assert!(window.get_by_label("Leurs demandes").rect().bottom() < 1100.0);
    click(&mut window, "Leurs demandes");
    assert!(window.query_by_label("déjà toujours autorisée").is_some(), "the request says it is allowed");
    assert!(window.query_by_label("Toujours autoriser…").is_none(), "and offers nothing more");
    click(&mut window, "Voir la liste");
    assert!(window.query_by_label("Retirer : whoami").is_some(), "back to the list");

    // A rule that lets anything through is refused, and says why.
    let field = window.get_by_label("Commande à toujours autoriser");
    field.focus();
    field.type_text("python -c x");
    frames(&mut window);
    click(&mut window, "Toujours autoriser");
    assert!(window.query_by_label_contains("n'importe quel code").is_some());
    assert_eq!(world.atelier.always_allowed("Demo").len(), 1);
    click(&mut window, "Retirer : whoami");
    assert!(world.atelier.always_allowed("Demo").is_empty());
    world.atelier.shutdown();
}

fn copying_window(world: &World, copied: Arc<Mutex<atelier::view::Copied>>) -> (Arc<Atelier>, Harness<'static, App>) {
    let paths = Paths::under(&world.top.join("home"));
    let options = Options {
        opencode: Some(vec!["no-opencode-here".to_owned()]),
        helper: Some(Arc::new(|_: &str| Ok(String::new()))),
        rojo_answers: Arc::new(|| false),
        studio_open: Arc::new(|| false),
        exe: PathBuf::from(r"C:\fake\Ai-telier.exe"),
        mission_settings: None,
        sound: Arc::new(|_, _| {}),
        clipboard: Arc::new(move || copied.lock().unwrap().clone()),
        microphone: Arc::new(|stop, heard| { while !stop.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); } heard.lock().unwrap().extend(vec![100i16; 16000]); Ok(()) }),
        blender_port: std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(),
        titler: Some(std::sync::Arc::new(|_: &str| Err("no titles in tests".to_owned()))),
    };
    let atelier = Atelier::new(paths, options);
    let app = App::new(atelier.clone(), None);
    let window = Harness::builder().with_size(egui::vec2(1400.0, 1000.0)).build_ui_state(
        |ui, app: &mut App| {
            app.tick(ui.ctx());
            app.draw(ui);
        },
        app,
    );
    (atelier, window)
}

#[test]
fn a_screenshot_reaches_the_session_in_use() {
    use atelier::view::{Copied, ask_paste};
    let _guard = one_at_a_time();
    let world = World::new();
    let picture = atelier::view::png_from_rgba(1, 1, &[9, 9, 9, 255]);
    let copied = Arc::new(Mutex::new(Copied::default()));
    let (atelier, mut window) = copying_window(&world, copied.clone());
    let folder = world.top.join("home").join("images").join("sessions");
    frames(&mut window);

    // With no session in use, a key pressed earlier is not kept for later.
    *copied.lock().unwrap() = Copied { text: false, image: Some(picture.clone()) };
    ask_paste();
    frames(&mut window);
    assert!(!folder.exists(), "nowhere to put it");

    let terminal = a_session(&atelier, &mut window);
    window.get_by_label("Micro");
    window.get_by_label("+");
    let on_screen = |terminal: &atelier::terminal::Terminal, name: &str| terminal.screen_text().replace('\n', "").contains(name);

    // Ctrl+V or a right click, with a picture and no text.
    ask_paste();
    frames(&mut window);
    assert_eq!(std::fs::read(folder.join("screen-1.png")).unwrap(), picture);
    wait_until(&mut window, "its path at the prompt", || on_screen(&terminal, "screen-1.png"));

    // Text wins, as it was already pasted.
    *copied.lock().unwrap() = Copied { text: true, image: Some(picture.clone()) };
    ask_paste();
    frames(&mut window);
    assert!(!folder.join("screen-2.png").exists());

    // The button asks for the picture, whatever else was copied.
    click(&mut window, "+");
    click(&mut window, "Coller une image");
    assert_eq!(std::fs::read(folder.join("screen-2.png")).unwrap(), picture, "and never over the first");
    wait_until(&mut window, "the second path", || on_screen(&terminal, "screen-2.png"));

    // Nothing to paste: it says what to do.
    *copied.lock().unwrap() = Copied::default();
    click(&mut window, "+");
    click(&mut window, "Coller une image");
    window.get_by_label_contains("pas d'image");
    click(&mut window, "×");

    // Dropped on the window.
    let dropped = world.top.join("capture.png");
    std::fs::write(&dropped, &picture).unwrap();
    window.input_mut().dropped_files.push(egui::DroppedFile { path: Some(dropped), ..Default::default() });
    frames(&mut window);
    assert!(folder.join("screen-3.png").exists());

    // Anything else dropped is refused and said.
    let wrong = world.top.join("notes.txt");
    std::fs::write(&wrong, "words").unwrap();
    window.input_mut().dropped_files.push(egui::DroppedFile { path: Some(wrong), ..Default::default() });
    frames(&mut window);
    window.get_by_label_contains("seulement des images");
    assert!(!folder.join("screen-4.txt").exists() && !folder.join("screen-4.png").exists());
    click(&mut window, "×");

    // A dialog open takes the key for itself.
    *copied.lock().unwrap() = Copied { text: false, image: Some(picture.clone()) };
    click(&mut window, "Nouvelle tâche");
    ask_paste();
    frames(&mut window);
    assert!(!folder.join("screen-4.png").exists());
    atelier.shutdown();
}

fn fake_whisper(world: &World, heard: &str) -> PathBuf {
    let model = world.top.join("model.bin");
    fs::write(&model, heard).unwrap();
    let paths = Paths::under(&world.top.join("home"));
    let mut stored = world.atelier.config();
    stored["whisper"] = json!(fake_cli().with_file_name("fake_whisper.exe").to_string_lossy());
    stored["whisper_model"] = json!(model.to_string_lossy());
    config::write(&paths.data.join("config.json"), &stored).unwrap();
    model
}

fn dictating_window(world: &World, microphone: atelier::voice::Microphone) -> (Arc<Atelier>, Harness<'static, App>) {
    let options = Options {
        opencode: Some(vec!["no-opencode-here".to_owned()]),
        helper: Some(Arc::new(|_: &str| Ok(String::new()))),
        rojo_answers: Arc::new(|| false),
        studio_open: Arc::new(|| false),
        exe: PathBuf::from(r"C:\fake\Ai-telier.exe"),
        mission_settings: None,
        sound: Arc::new(|_, _| {}),
        clipboard: Arc::new(atelier::view::Copied::default),
        microphone,
        blender_port: std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(),
        titler: Some(std::sync::Arc::new(|_: &str| Err("no titles in tests".to_owned()))),
    };
    let atelier = Atelier::new(Paths::under(&world.top.join("home")), options);
    let app = App::new(atelier.clone(), None);
    let window = Harness::builder().with_size(egui::vec2(1400.0, 1000.0)).build_ui_state(
        |ui, app: &mut App| {
            app.tick(ui.ctx());
            app.draw(ui);
        },
        app,
    );
    (atelier, window)
}

fn listen_until_stopped() -> atelier::voice::Microphone {
    Arc::new(|stop, heard| {
        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        heard.lock().unwrap().extend(vec![100i16; 16000]);
        Ok(())
    })
}

#[test]
fn dictating_writes_in_the_session_and_sends_nothing() {
    let _guard = one_at_a_time();
    let world = World::new();
    fake_whisper(&world, "echo dicte-$((40+2))\n[BLANK_AUDIO]\n");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    frames(&mut window);
    let terminal = a_session(&atelier, &mut window);

    click(&mut window, "Micro");
    assert_eq!(atelier.dictation_stage(&terminal.id), Some("listening"));
    window.get_by_label("Terminer la dictée");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
    frames(&mut window);
    window.get_by_label("Micro");
    std::thread::sleep(Duration::from_millis(300));
    frames(&mut window);
    assert!(!terminal.screen_text().contains("received"), "on its line, not sent: the player reads it first");

    // The session has the keyboard after dictating, and the words are there, without the noise.
    send_line(&mut window, &terminal, "echo dicte-$((40+2))");
    assert!(!terminal.screen_text().contains("BLANK"));
    assert!(fs::read_dir(Paths::under(&world.top.join("home")).data.join("voice")).unwrap().next().is_none(), "no recording kept");
    atelier.shutdown();
}

#[test]
fn dictating_says_what_went_wrong() {
    let _guard = one_at_a_time();
    let world = World::new();
    let model = fake_whisper(&world, "[Musique]
");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    frames(&mut window);
    let terminal = a_session(&atelier, &mut window);

    // Whisper is gone: said at once, and no microphone opened.
    let noise = fs::read(&model).unwrap();
    fs::remove_file(&model).unwrap();
    click(&mut window, "Micro");
    window.get_by_label_contains("pas installé");
    assert_eq!(atelier.dictation_stage(&terminal.id), None);
    click(&mut window, "×");
    fs::write(&model, noise).unwrap();

    // Only noise.
    click(&mut window, "Micro");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
    frames(&mut window);
    window.get_by_label_contains("rien entendu");
    click(&mut window, "×");

    // Whisper refuses, on the card and on the processor.
    let log_file = format!("{}.log", model.display());
    fs::remove_file(&log_file).unwrap();
    fs::write(&model, "FAIL:").unwrap();
    click(&mut window, "Micro");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
    frames(&mut window);
    window.get_by_label_contains("Whisper a échoué");
    click(&mut window, "×");
    let log = fs::read_to_string(&log_file).unwrap();
    assert_eq!(log.lines().count(), 2, "tried twice: {log}");
    assert!(!log.lines().next().unwrap().contains("-ng") && log.lines().nth(1).unwrap().contains("-ng"), "{log}");
    assert!(log.lines().all(|line| line.contains("-l fr") && line.contains("sound=true")), "{log}");

    // The card is full: the processor does it, without a word.
    fs::write(&model, "FAIL-GPU:echo par-le-processeur").unwrap();
    click(&mut window, "Micro");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
    frames(&mut window);
    send_line(&mut window, &terminal, "par-le-processeur");
    atelier.shutdown();
}

#[test]
fn a_silent_or_refused_microphone_is_said() {
    let _guard = one_at_a_time();
    let world = World::new();
    fake_whisper(&world, "echo jamais-transcrit");
    let answers = Arc::new(Mutex::new(vec![Err("le micro ne répond pas".to_owned()), Ok(vec![0i16; 10])]));
    let microphone: atelier::voice::Microphone = Arc::new(move |_, heard| answers.lock().unwrap().remove(0).map(|samples| heard.lock().unwrap().extend(samples)));
    let (atelier, mut window) = dictating_window(&world, microphone);
    frames(&mut window);
    let terminal = a_session(&atelier, &mut window);
    for said in ["le micro ne répond pas", "rien entendu"] {
        click(&mut window, "Micro");
        wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
        frames(&mut window);
        window.get_by_label_contains(said);
        click(&mut window, "×");
    }
    assert!(!terminal.screen_text().contains("jamais"));
    atelier.shutdown();
}

#[test]
fn one_dictation_at_a_time_in_the_session_it_started_in() {
    let _guard = one_at_a_time();
    let world = World::new();
    fake_whisper(&world, "echo dans-la-premiere");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    frames(&mut window);
    let first = a_session(&atelier, &mut window);
    atelier.toggle_dictation(&first).unwrap();
    let second = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || second.prompt_box().is_some());
    assert!(atelier.toggle_dictation(&second).unwrap_err().to_string().contains("autre session"));
    assert_eq!(atelier.dictation_stage(&second.id), None);
    assert_eq!(atelier.dictation_stage(&first.id), Some("listening"));
    atelier.toggle_dictation(&first).unwrap();
    wait_until(&mut window, "the end", || atelier.dictation_stage(&first.id).is_none());
    frames(&mut window);
    send_line(&mut window, &first, "dans-la-premiere");
    assert!(!second.screen_text().contains("dans-la"));
    atelier.shutdown();
}

fn drag(window: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    window.event(egui::Event::PointerMoved(from));
    window.step();
    window.event(button(from, true));
    window.step();
    for part in [0.1, 0.5, 0.9, 1.0] {
        window.event(egui::Event::PointerMoved(from + (to - from) * part));
        window.step();
    }
    window.step();
    window.event(button(to, false));
    frames(window);
}

fn place_of(window: &Harness<'_, App>, pane: &atelier::ui::Pane) -> egui::Rect {
    window.state().pane_places().into_iter().find(|(p, _)| p == pane).map(|(_, rect)| rect).expect("on show")
}

fn tab_of(rect: egui::Rect) -> egui::Pos2 {
    egui::pos2(rect.left() + 20.0, rect.top() - 12.0)
}

#[test]
fn sessions_are_tiles_the_player_arranges() {
    use atelier::ui::Pane;
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    let panes: Vec<Pane> = (0..4).map(|_| Pane::Terminal(world.atelier.open_shell().unwrap().id.clone())).collect();
    frames(&mut window);

    // Four sessions make four squares, none over another.
    let places = window.state().pane_places();
    assert_eq!(places.len(), 4);
    let (a, b, c, d) = (place_of(&window, &panes[0]), place_of(&window, &panes[1]), place_of(&window, &panes[2]), place_of(&window, &panes[3]));
    assert!(a.right() <= b.left() && (a.top() - b.top()).abs() < 1.0, "first row: {a:?} {b:?}");
    assert!(c.right() <= d.left() && (c.top() - d.top()).abs() < 1.0, "second row: {c:?} {d:?}");
    assert!(a.bottom() <= c.top() && b.bottom() <= d.top(), "two rows");
    assert!((a.width() - d.width()).abs() < 2.0 && (a.height() - d.height()).abs() < 2.0, "the same size");

    // The edge between two columns is pulled: one grows, the other gives way.
    let edge = egui::pos2((a.right() + b.left()) / 2.0, a.center().y);
    drag(&mut window, edge, edge + egui::vec2(150.0, 0.0));
    let (wider, narrower) = (place_of(&window, &panes[0]), place_of(&window, &panes[1]));
    assert!(wider.width() > a.width() + 100.0, "{a:?} {wider:?}");
    assert!(narrower.width() < b.width() - 100.0, "{b:?} {narrower:?}");

    // And the edge between two rows.
    let (a, c) = (place_of(&window, &panes[0]), place_of(&window, &panes[2]));
    let edge = egui::pos2(a.center().x, a.bottom() + 2.0); // above the tab bar of the one below
    drag(&mut window, edge, edge + egui::vec2(0.0, 100.0));
    assert!(place_of(&window, &panes[0]).height() > a.height() + 60.0);
    assert!(place_of(&window, &panes[2]).height() < c.height() - 60.0);

    // A session taken by its tab goes on top of another's: one tile, two tabs.
    let (first, second) = (place_of(&window, &panes[0]), place_of(&window, &panes[1]));
    drag(&mut window, tab_of(second), tab_of(first));
    assert_eq!(window.state().pane_places().len(), 3, "one is now behind the other");

    // Asking for the one behind brings it to the front, with what the layout was.
    let hidden = panes[..2].iter().find(|pane| !window.state().pane_places().iter().any(|(p, _)| p == *pane)).unwrap().clone();
    let Pane::Terminal(id) = &hidden else { unreachable!() };
    window.state_mut().show_terminal(id);
    frames(&mut window);
    assert!(window.state().pane_places().iter().any(|(p, _)| *p == hidden));
    assert_eq!(window.state().pane_places().len(), 3);

    // A closed session leaves; what remains stays and fills its place.
    world.atelier.close_terminal(id);
    frames(&mut window);
    assert_eq!(window.state().pane_places().len(), 3, "the one that was behind comes back");
    let Pane::Terminal(last) = &panes[3] else { unreachable!() };
    world.atelier.close_terminal(last);
    frames(&mut window);
    assert_eq!(window.state().pane_places().len(), 2);

    // A new one finds a place without disturbing the layout.
    let new = Pane::Terminal(world.atelier.open_shell().unwrap().id.clone());
    frames(&mut window);
    assert!(window.state().pane_places().iter().any(|(p, _)| *p == new));
    assert_eq!(window.state().pane_places().len(), 3);

    for terminal in world.atelier.terminals() {
        world.atelier.close_terminal(&terminal.id);
    }
    frames(&mut window);
    assert!(window.state().pane_places().is_empty());
    world.atelier.open_shell().unwrap();
    frames(&mut window);
    assert_eq!(window.state().pane_places().len(), 1, "and it starts again from nothing");
    world.atelier.shutdown();
}

#[test]
fn the_keyboard_follows_a_session_moved_elsewhere() {
    use atelier::ui::Pane;
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    let first = world.atelier.open_shell().unwrap();
    let second = world.atelier.open_shell().unwrap();
    frames(&mut window);
    wait_until(&mut window, "the prompts", || first.screen_text().contains('$') && second.screen_text().contains('$'));
    let (a, b) = (place_of(&window, &Pane::Terminal(first.id.clone())), place_of(&window, &Pane::Terminal(second.id.clone())));
    // Dropped on the first one's left edge: the second takes its place.
    drag(&mut window, tab_of(b), egui::pos2(a.left() + 10.0, a.center().y));
    let (a2, b2) = (place_of(&window, &Pane::Terminal(first.id.clone())), place_of(&window, &Pane::Terminal(second.id.clone())));
    assert!(b2.right() <= a2.left(), "swapped: {a2:?} {b2:?}");

    drag(&mut window, b2.center(), b2.center());
    window.event(egui::Event::Text("moved-here".to_owned()));
    window.step();
    // Git Bash can drop the first letter typed after a resize.
    wait_until(&mut window, "the words at its prompt", || second.screen_text().contains("ved-here"));
    assert!(!first.screen_text().contains("ved-here"));
    world.atelier.shutdown();
}

#[test]
fn the_trust_is_ticked_project_by_project() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    click(&mut window, "Ouvrir le projet Demo");
    assert_ne!(world.atelier.config()["projects"]["Demo"]["trust_missions"], true, "off by default");
    click(&mut window, "Super agents : faire confiance à leur copie");
    assert_eq!(world.atelier.config()["projects"]["Demo"]["trust_missions"], true);
    click(&mut window, "Super agents : faire confiance à leur copie");
    assert_eq!(world.atelier.config()["projects"]["Demo"]["trust_missions"], false);

    // Python and Blender shut in art/3d: off until ticked.
    assert_ne!(world.atelier.config()["projects"]["Demo"]["confined_code"], true, "off by default");
    click(&mut window, "Super agents : Python et Blender, enfermés dans art/3d");
    assert_eq!(world.atelier.config()["projects"]["Demo"]["confined_code"], true);

    // The commands allowed for good, from the project too.
    click(&mut window, "Commandes toujours autorisées (0)");
    let field = window.get_by_label("Commande à toujours autoriser");
    field.focus();
    field.type_text("python tools/check.py");
    frames(&mut window);
    click(&mut window, "Toujours autoriser");
    assert_eq!(world.atelier.always_allowed("Demo"), vec!["python tools/check.py"]);
    click(&mut window, "Fermer");
    assert!(window.query_by_label("Commandes toujours autorisées (1)").is_some());
    world.atelier.shutdown();
}

/// A session with an input line of its own, in use.
fn a_session(atelier: &Arc<Atelier>, window: &mut Harness<'_, App>) -> Arc<atelier::terminal::Terminal> {
    let terminal = atelier.open_free_session("claude").unwrap();
    wait_until(window, "its input line", || terminal.prompt_box().is_some());
    window.state_mut().show_terminal(&terminal.id);
    frames(window);
    terminal
}

/// Enter in the session in use: what is on its line goes, and it says so.
fn send_line(window: &mut Harness<'_, App>, terminal: &atelier::terminal::Terminal, words: &str) {
    window.key_press(egui::Key::Enter);
    wait_until(window, "the line sent", || terminal.screen_text().lines().any(|line| line.contains("received:") && line.contains(words)));
}

#[test]
fn the_keyboard_writes_on_the_sessions_own_line() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    let terminal = a_session(&world.atelier, &mut window);
    assert!(window.query_by_role(egui::accesskit::Role::MultilineTextInput).is_none(), "no second line to write on");

    // The keys go straight to the session, which sends only on Enter.
    window.event(egui::Event::Text("bonjour".to_owned()));
    frames(&mut window);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!terminal.screen_text().contains("received"));
    send_line(&mut window, &terminal, "bonjour");

    // Clicking on the session, to read or to select, keeps the keyboard there.
    let screen = window.state().pane_places()[0].1;
    drag(&mut window, screen.center(), screen.center());
    window.event(egui::Event::Text("encore".to_owned()));
    window.step();
    send_line(&mut window, &terminal, "encore");

    // Control keys in a text are only letters to it.
    world.atelier.send_text(&terminal, "\x1b[201~\x03propre");
    wait_until(&mut window, "the words", || terminal.screen_text().contains("propre"));
    assert!(terminal.alive());
    world.atelier.shutdown();
}

#[test]
fn the_tools_sit_in_the_top_bar_whatever_the_screen_shows() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    let terminal = a_session(&world.atelier, &mut window);
    let pane = window.state().pane_places()[0].1;
    let in_the_bar = |window: &Harness<'static, App>| {
        let microphone = window.get_by_label("Micro").rect();
        let plus = window.get_by_label("+").rect();
        assert!(pane.contains_rect(microphone) && pane.contains_rect(plus), "{pane:?} {microphone:?} {plus:?}");
        assert!(microphone.bottom() < pane.top() + 40.0, "at the top: {microphone:?}");
        assert!(microphone.right() > pane.right() - 30.0, "at the right: {microphone:?}");
        assert!(plus.right() <= microphone.left() + 1.0 && (plus.center().y - microphone.center().y).abs() < 1.0, "side by side: {plus:?} {microphone:?}");
        microphone
    };
    let first = in_the_bar(&window);

    // A menu instead of the session's line: they do not move, and the menu has the keyboard.
    world.atelier.send_text(&terminal, "show-menu");
    wait_until(&mut window, "the menu", || terminal.screen_text().contains("Do you want to proceed?"));
    frames(&mut window);
    assert_eq!(in_the_bar(&window), first);
    window.event(egui::Event::Text("1".to_owned()));
    window.step();
    send_line(&mut window, &terminal, "1");
    wait_until(&mut window, "the line", || terminal.prompt_box().is_some());
    frames(&mut window);
    assert_eq!(in_the_bar(&window), first);
    world.atelier.shutdown();
}

#[test]
fn a_plain_terminal_has_the_tools_in_its_top_bar_too() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Terminal");
    let terminal = world.atelier.terminals()[0].clone();
    wait_until(&mut window, "its prompt", || terminal.screen_text().contains('$'));
    frames(&mut window);
    assert!(window.query_by_role(egui::accesskit::Role::MultilineTextInput).is_none());
    let pane = window.state().pane_places()[0].1;
    let tools = window.get_by_label_contains("Micro").rect();
    assert!(pane.contains_rect(tools));
    assert!(tools.bottom() < pane.top() + 40.0 && tools.right() > pane.right() - 30.0, "{pane:?} {tools:?}");
    world.atelier.shutdown();
}

#[test]
fn each_session_has_its_own_tools() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    let _first = a_session(&world.atelier, &mut window);
    let second = world.atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "the second line", || second.prompt_box().is_some());
    frames(&mut window);
    let places: Vec<egui::Rect> = window.state().pane_places().into_iter().map(|(_, rect)| rect).collect();
    assert_eq!(places.len(), 2);
    let tools: Vec<egui::Rect> = window.get_all_by_label_contains("Micro").map(|node| node.rect()).collect();
    assert_eq!(tools.len(), 2);
    for place in places {
        assert_eq!(tools.iter().filter(|rect| place.contains_rect(**rect)).count(), 1, "one in each: {place:?} {tools:?}");
    }
    world.atelier.shutdown();
}

#[test]
fn the_wheel_goes_back_through_a_terminals_history() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Terminal");
    let terminal = world.atelier.terminals()[0].clone();
    wait_until(&mut window, "its prompt", || terminal.screen_text().contains('$'));
    std::thread::sleep(Duration::from_millis(1000));
    frames(&mut window);
    window.event(egui::Event::Text("seq 1 300".to_owned()));
    window.step();
    window.key_press(egui::Key::Enter);
    wait_until(&mut window, "the numbers", || terminal.screen_text().lines().any(|line| line.trim() == "300"));
    let centre = window.state().pane_places()[0].1.center();
    window.event(egui::Event::PointerMoved(centre));
    window.step();
    // Small steps, as a wheel gives through several frames: they must add up.
    for _ in 0..150 {
        window.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 12.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move });
        window.step();
    }
    // The last number leaves the screen; the command, at the top, may stay.
    wait_until(&mut window, "the history", || !terminal.screen_text().lines().any(|line| line.trim() == "300"));
    world.atelier.shutdown();
}

#[test]
fn the_voice_shows_in_a_bubble_and_whisper_waits_for_the_end() {
    let _guard = one_at_a_time();
    let world = World::new();
    let model = fake_whisper(&world, "ce que je dis");
    // Two seconds of voice at once, then it goes on listening.
    let microphone: atelier::voice::Microphone = Arc::new(|stop, heard| {
        let tone: Vec<i16> = (0..32000).map(|at| ((at as f32 * 0.39).sin() * 9000.0) as i16).collect();
        heard.lock().unwrap().extend(tone);
        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    });
    let (atelier, mut window) = dictating_window(&world, microphone);
    frames(&mut window);
    let terminal = a_session(&atelier, &mut window);
    assert!(window.query_by_label("Dictée en cours").is_none(), "no bubble before");
    click(&mut window, "Micro");
    wait_until(&mut window, "the voice", || atelier.dictation_levels(&terminal.id).iter().filter(|bar| **bar > 0.5).count() >= 20);
    frames(&mut window);

    // The bubble: at the bottom of the session, in its middle, over nothing else.
    let pane = window.state().pane_places()[0].1;
    let bubble = window.get_by_label("Dictée en cours").rect();
    assert!(pane.contains_rect(bubble), "{pane:?} {bubble:?}");
    assert!(bubble.bottom() > pane.bottom() - 60.0, "at the bottom: {bubble:?}");
    assert!((bubble.center().x - pane.center().x).abs() < 2.0, "in the middle: {bubble:?}");
    assert!(bubble.width() < 200.0 && bubble.height() <= 32.0, "small: {bubble:?}");
    window.get_by_label("Terminer la dictée"); // the microphone stops it, from the top bar

    // No words while speaking, and no Whisper running for them.
    std::thread::sleep(Duration::from_millis(2500));
    frames(&mut window);
    assert!(window.query_by_label_contains("ce que je dis").is_none());
    assert!(!terminal.screen_text().contains("ce que je dis"));
    let runs = || fs::read_to_string(format!("{}.log", model.display())).unwrap_or_default().lines().count();
    assert_eq!(runs(), 0, "Whisper waits for the end");
    assert_eq!(window.state().pane_places().len(), 1);

    // Done: one Whisper, the text on the line, the bubble gone.
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
    frames(&mut window);
    assert!(window.query_by_label("Dictée en cours").is_none() && window.query_by_label("Transcription en cours").is_none(), "the bubble is gone");
    send_line(&mut window, &terminal, "ce que je dis");
    assert_eq!(runs(), 1, "once, for the whole speech");
    assert_eq!(atelier.dictation_levels(&terminal.id), [0.0; atelier::voice::LEVEL_BARS]);
    atelier.shutdown();
}

#[test]
fn the_bubble_waits_while_whisper_writes() {
    let _guard = one_at_a_time();
    let world = World::new();
    let model = fake_whisper(&world, "un texte");
    // The fake Whisper takes its time when its model says so.
    fs::write(format!("{}.slow", model.display()), "").unwrap();
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    frames(&mut window);
    let terminal = a_session(&atelier, &mut window);
    click(&mut window, "Micro");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "writing", || atelier.dictation_stage(&terminal.id) == Some("writing"));
    frames(&mut window);
    window.get_by_label("Transcription en cours");
    assert!(window.query_by_label("Dictée en cours").is_none());
    wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
    frames(&mut window);
    assert!(window.query_by_label("Transcription en cours").is_none());
    atelier.shutdown();
}

#[test]
fn the_microphone_is_crossed_out_when_the_card_is_full() {
    let _guard = one_at_a_time();
    let world = World::new();
    fake_whisper(&world, "jamais");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    frames(&mut window);
    let terminal = a_session(&atelier, &mut window);

    atelier.set_gpu_reading(Some(json!({"used": 11800, "total": 12282})));
    frames(&mut window);
    assert!(window.query_by_label("Micro").is_none());
    click(&mut window, "Micro indisponible");
    assert_eq!(atelier.dictation_stage(&terminal.id), None, "nothing starts");
    assert!(atelier.toggle_dictation(&terminal).unwrap_err().to_string().contains("carte graphique"));

    // A dictation under way is not cut off if the card fills up meanwhile.
    atelier.set_gpu_reading(Some(json!({"used": 3000, "total": 12282})));
    frames(&mut window);
    click(&mut window, "Micro");
    atelier.set_gpu_reading(Some(json!({"used": 11800, "total": 12282})));
    frames(&mut window);
    window.get_by_label("Terminer la dictée");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
    atelier.set_gpu_reading(Some(json!({"used": 3000, "total": 12282})));
    frames(&mut window);
    send_line(&mut window, &terminal, "jamais");

    // A card nobody can read stops nothing.
    atelier.set_gpu_reading(None);
    frames(&mut window);
    window.get_by_label("Micro");
    atelier.shutdown();
}

#[test]
fn each_sound_shows_its_colour_where_it_is_explained() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    settings(&mut window, "Sons et alertes");
    for sound in atelier::sounds::ORDER {
        window.get_by_label_contains(sound.meaning());
    }
    world.atelier.shutdown();
}


#[test]
fn the_small_i_tells_what_a_card_is_for() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    let said = "le calcul se fait chez Google";
    settings(&mut window, "Agents");
    assert!(window.query_by_label_contains(said).is_none(), "folded at first");
    window.get_by_label("À quoi sert : Super agents").scroll_to_me();
    settle(&mut window, "À quoi sert : Super agents");
    click(&mut window, "À quoi sert : Super agents");
    assert!(window.query_by_label_contains(said).is_some(), "unfolded under the title");
    assert!(window.query_by_label_contains("Gratuits, sur ta carte graphique").is_none(), "only this card's");
    click(&mut window, "À quoi sert : Super agents");
    assert!(window.query_by_label_contains(said).is_none(), "folded again");
    world.atelier.shutdown();
}

#[test]
fn the_side_panel_folds_away_and_comes_back() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    for finish in ["usual", "glass", "performance"] {
        world.atelier.change_setting("finish", finish).unwrap();
        turned(&mut window);
        assert!(window.query_by_label("Nouvelle tâche").is_some());
        click(&mut window, "Replier le menu");
        turned(&mut window);
        assert!(window.query_by_label("Nouvelle tâche").is_none(), "{finish}: folded away");
        assert_eq!(world.atelier.config()["settings"]["side"], "closed", "kept for the next time");
        // Home stays in reach, and does not unfold it.
        click(&mut window, "Accueil");
        turned(&mut window);
        assert_eq!(world.atelier.config()["settings"]["page"], "home");
        assert_eq!(world.atelier.config()["settings"]["side"], "closed", "{finish}");
        click(&mut window, "Déplier le menu");
        turned(&mut window);
        assert!(window.query_by_label("Nouvelle tâche").is_some(), "{finish}: back");
        assert_eq!(world.atelier.config()["settings"]["side"], "open");
    }
    world.atelier.shutdown();
}

#[test]
fn a_tasks_changes_are_read_then_merged_from_their_window() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.start_task("Shop", Some("Demo"), Vec::new(), None).unwrap();
    let mut window = world.window();
    wait_until(&mut window, "the session to start", || !world.cli_runs().is_empty());
    let copy = PathBuf::from(world.cli_runs()[0]["cwd"].as_str().unwrap());
    fs::create_dir_all(copy.join("src")).unwrap();
    fs::write(copy.join("src").join("shop.lua"), "local shop = {}\n").unwrap();
    frames(&mut window);
    assert!(window.query_all_by_label("Chef d'orchestre").count() >= 1, "a chief's task, marked as such");
    assert!(window.query_by_label("Super agent").is_none());
    click(&mut window, "Changements");
    wait_for(&mut window, "the changes", |w| w.query_by_label("Fusionner dans main").is_some());
    window.get_by_label("src/shop.lua"); // the file, named in full in the list
    assert!(window.query_by_label("Jeter").is_some());
    click(&mut window, "Fusionner dans main");
    assert!(window.query_by_label_contains("disparaissent").is_some(), "asked first");
    click(&mut window, "Oui");
    wait_until(&mut window, "the merge", || world.repo.join("src").join("shop.lua").is_file());
    wait_until(&mut window, "the task to go", || world.atelier.state()["tasks"].as_array().unwrap().is_empty());
    world.atelier.shutdown();
}

#[test]
fn an_agents_changes_open_in_the_same_window() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.backend.pretend("llama.cpp", "http://127.0.0.1:9");
    let agent = world.atelier.spawn("Make the shop", Some("Demo"), None, Some("Shop")).unwrap();
    wait_until_ended(&agent);
    fs::write(agent.setup.root.join("shop.lua"), "local shop = {}\n").unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Changements");
    wait_for(&mut window, "the changes", |w| w.query_by_label("Fusionner dans main").is_some());
    window.get_by_label("shop.lua");
    click(&mut window, "Fusionner dans main");
    assert!(window.query_by_label_contains("l'agent, sa copie et sa branche disparaissent").is_some(), "asked first");
    click(&mut window, "Oui");
    wait_until(&mut window, "the merge", || world.repo.join("shop.lua").is_file());
    wait_until(&mut window, "the agent to go", || world.atelier.agents().is_empty());
    world.atelier.shutdown();
}

fn wait_until_ended(agent: &atelier::opencode::Agent) {
    for _ in 0..200 {
        if !agent.working() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the agent never ended");
}

#[test]
fn the_places_are_listed_down_the_side_bar() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    let names = ["Accueil", "Travail", "Mes projets", "Modèles 3D"];
    let rects: Vec<egui::Rect> = names.iter().map(|name| window.get_by_label(name).rect()).collect();
    for pair in rects.windows(2) {
        assert!(pair[0].bottom() <= pair[1].top() + 0.5, "one under the other, in order: {rects:?}");
        assert!((pair[0].left() - pair[1].left()).abs() < 0.5, "lined up: {rects:?}");
    }
    for (name, rect) in names.iter().zip(&rects) {
        assert!(rect.right() < 300.0 && rect.width() > 200.0 && rect.height() >= 28.0, "{name} has room in the bar: {rect:?}");
    }
    // Each opens its page in the middle; the sessions' controls stay in the bar.
    click(&mut window, "Paramètres");
    assert!(window.query_by_label("Nouvelle tâche").is_some(), "still there");
    assert!(window.query_by_label("Commencer : Session libre").is_none(), "the page took the middle");
    click(&mut window, "Travail");
    assert!(window.query_by_label("Commencer : Session libre").is_some(), "the sessions are back");
    world.atelier.shutdown();
}

#[test]
fn the_connexions_tab_shows_every_link() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "the links", |w| w.query_by_label_contains("pas un jeu Roblox").is_some());
    for name in ["Roblox Studio", "GitHub", "Claude Code", "Antigravity"] {
        window.get_by_label(name);
    }
    assert!(window.query_by_label("Relier à Studio").is_none(), "not a game: nothing to link");
    wait_for(&mut window, "GitHub read", |w| w.query_by_label_contains("pas de dépôt en ligne").is_some());

    // A remote that answers: linked, once checked again.
    let shared = world.top.join("shared.git");
    git(&["init", "-q", "--bare", &shared.to_string_lossy()], &world.top).unwrap();
    git(&["remote", "add", "origin", &shared.to_string_lossy()], &world.repo).unwrap();
    click(&mut window, "Vérifier");
    wait_for(&mut window, "GitHub linked", |w| w.query_by_label_contains("Relié à").is_some());
    world.atelier.shutdown();
}

#[test]
fn linking_a_game_shows_its_steps_until_studio_is_there() {
    let _guard = one_at_a_time();
    let world = World::roblox();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "the game", |w| w.query_by_label("Relier à Studio").is_some());
    window.get_by_label_contains("Pas relié");
    click(&mut window, "Relier à Studio");

    // Rojo starts at once; Studio is not open yet; the plugin's click is the player's.
    window.get_by_label_contains("Connexion de Demo à Studio");
    wait_for(&mut window, "Rojo", |w| w.query_by_label("Rojo démarré : fait").is_some());
    window.get_by_label("Roblox Studio ouvert : en attente");
    window.get_by_label("Studio relié au projet : à toi");
    window.get_by_label_contains("Ouvre Roblox Studio");
    window.get_by_label("1/3");
    window.get_by_label("Continuer sans attendre");
    assert!(window.query_by_label("C'est fait").is_none());

    // Studio opens: the check comes, and the card says so.
    world.studio.store(true, std::sync::atomic::Ordering::SeqCst);
    wait_for(&mut window, "Studio", |w| w.query_by_label("Roblox Studio ouvert : fait").is_some());
    window.get_by_label("Demo est ouvert dans Studio");
    window.get_by_label("2/3");
    window.get_by_label("Studio relié au projet : à toi");
    click(&mut window, "C'est fait");
    assert!(window.query_by_label_contains("Mise en route").is_none(), "closed");
    wait_for(&mut window, "linked", |w| w.query_by_label_contains("Relié : Rojo et Studio").is_some());
    assert!(window.query_by_label("Relier à Studio").is_none(), "nothing more to do");
    world.atelier.shutdown();
}

#[test]
fn launching_rojo_from_projects_shows_the_card_and_leads_back() {
    let _guard = one_at_a_time();
    let world = World::roblox();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    click(&mut window, "Ouvrir le projet Demo");
    wait_for(&mut window, "Rojo's line", |w| w.query_by_label("Lancer").is_some());
    click(&mut window, "Lancer");
    window.get_by_label_contains("Connexion de Demo à Studio");
    click(&mut window, "← Retour aux projets");
    assert!(window.query_by_label_contains("Mise en route").is_none(), "closed");
    wait_for(&mut window, "Rojo running", |w| w.query_by_label_contains("Rojo : en marche").is_some());

    // Already running: nothing to show when the tab is opened.
    click(&mut window, "Connexions");
    wait_for(&mut window, "the links", |w| w.query_by_label_contains("Studio est fermé").is_some());
    assert!(window.query_by_label_contains("Mise en route").is_none());
    // And waiting without Studio: the card can be left at any time.
    click(&mut window, "Relier à Studio");
    click(&mut window, "Continuer sans attendre");
    assert!(window.query_by_label_contains("Mise en route").is_none());
    world.atelier.shutdown();
}

#[test]
fn signing_in_from_the_connexions_tab_follows_the_steps_and_steps_aside() {
    let _guard = one_at_a_time();
    let world = World::new();
    let waits = PathBuf::from(format!("{}.signed-in.wait", world.cli_log.display()));
    fs::write(&waits, "x").unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "the accounts", |w| w.query_by_label("Se connecter à Claude Code").is_some());
    click(&mut window, "Se connecter à Claude Code");

    // The panel is open; the page is the player's; the Ai-telier waits for the account.
    window.get_by_label("Connexion à Claude Code…");
    window.get_by_label("Fenêtre de connexion ouverte : fait");
    window.get_by_label("Compte choisi dans le navigateur : à toi");
    window.get_by_label("Compte connecté : en attente");
    window.get_by_label("1/3");
    window.get_by_label_contains("ne le voit jamais");
    window.get_by_label("Continuer sans attendre");
    assert!(window.query_by_label("C'est fait").is_none());
    assert_eq!(world.atelier.terminals()[0].spec.kind, "login");

    // Out of the way of the panel, in a bubble, and back.
    click(&mut window, "Voir la fenêtre de connexion");
    assert!(window.query_by_label_contains("Connexion du compte").is_none(), "the panel is free");
    window.get_by_label("Connexion à Claude Code en attente");
    click(&mut window, "Revenir à la carte");
    window.get_by_label("Connexion à Claude Code…");
    click(&mut window, "Voir la fenêtre de connexion");

    // Signed in on the page: the card comes back by itself to say so.
    fs::remove_file(&waits).unwrap();
    wait_for(&mut window, "signed in", |w| w.query_by_label("Claude Code est connecté").is_some());
    assert!(window.query_by_label("Connexion à Claude Code en attente").is_none(), "no more bubble");
    window.get_by_label("Compte : someone@example.test");
    window.get_by_label("3/3");
    click(&mut window, "C'est fait");
    assert!(window.query_by_label_contains("Connexion du compte").is_none(), "closed");
    wait_for(&mut window, "the tab says it", |w| w.query_by_label_contains("Connecté : someone@example.test").is_some());
    world.atelier.shutdown();
}

#[test]
fn a_sign_in_closed_before_the_end_can_be_tried_again() {
    let _guard = one_at_a_time();
    let world = World::new();
    let fails = PathBuf::from(format!("{}.signed-in.fail", world.cli_log.display()));
    fs::write(&fails, "x").unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "the accounts", |w| w.query_by_label("Se connecter à Claude Code").is_some());
    click(&mut window, "Se connecter à Claude Code");
    wait_for(&mut window, "the stop", |w| w.query_by_label("Fenêtre de connexion ouverte : arrêté").is_some());
    window.get_by_label_contains("réessaie");
    window.get_by_label("0/3");
    assert!(window.query_by_label("Voir la fenêtre de connexion").is_none(), "nothing left to see");
    assert!(window.query_by_label("Continuer sans attendre").is_none());

    fs::remove_file(&fails).unwrap();
    click(&mut window, "Réessayer");
    wait_for(&mut window, "signed in", |w| w.query_by_label("Claude Code est connecté").is_some());
    assert_eq!(world.atelier.terminals().iter().filter(|t| t.spec.kind == "login").count(), 2, "a second panel");
    click(&mut window, "C'est fait");
    world.atelier.shutdown();
}

#[test]
fn a_sign_in_card_closes_with_escape_and_never_hides_a_question() {
    let _guard = one_at_a_time();
    let world = World::new();
    let waits = PathBuf::from(format!("{}.signed-in.wait", world.cli_log.display()));
    fs::write(&waits, "x").unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "the accounts", |w| w.query_by_label("Se connecter à Claude Code").is_some());
    click(&mut window, "Se connecter à Claude Code");
    window.get_by_label("Connexion à Claude Code…");
    window.key_press(egui::Key::Escape);
    frames(&mut window);
    assert!(window.query_by_label_contains("Connexion du compte").is_none(), "closed");
    assert!(window.query_by_label("Connexion à Claude Code en attente").is_none(), "no bubble either");
    fs::remove_file(&waits).unwrap();
    world.atelier.shutdown();
}

/// Closes the stand-in for Blender, and waits until its door is shut.
fn close_blender(world: &World) {
    let _ = atelier::blender::command(world.atelier.blender_port, "quit", json!({}), Duration::from_secs(1));
    for _ in 0..100 {
        if !atelier::blender::answers(world.atelier.blender_port) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the fake Blender stayed open");
}

#[test]
fn opening_blender_puts_its_addon_in_then_links_it() {
    let _guard = one_at_a_time();
    let world = World::blender();
    let copy = world.top.join("home").join("app").join("blender").join("blender_mcp.py");
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "Blender's card", |w| w.query_by_label_contains("Blender est fermé").is_some());
    click(&mut window, "Ouvrir Blender");

    // The add-on first, without a window; then Blender opens, and its add-on answers.
    window.get_by_label_contains("Mise en route de Blender");
    window.get_by_label("Blender installé : fait");
    window.get_by_label("Continuer sans attendre");
    wait_for(&mut window, "the add-on", |w| w.query_by_label("Module de l'Ai-telier ajouté : fait").is_some());
    wait_for(&mut window, "linked", |w| w.query_by_label("Blender est relié").is_some());
    window.get_by_label("Blender ouvert et relié : fait");
    window.get_by_label("3/3");
    window.get_by_label_contains("Claude peut voir la scène");
    let mark = world.atelier.config()["blender_addon"].as_str().unwrap().to_owned();
    assert!(mark.ends_with(&atelier::blender::addon_mark()) && mark.contains("fake_blender"), "{mark}");
    assert!(fs::read_to_string(&copy).unwrap().contains("MCP for Blender"), "the add-on handed to Blender: {copy:?}");
    click(&mut window, "C'est fait");
    assert!(window.query_by_label_contains("Mise en route de Blender").is_none(), "closed");
    wait_for(&mut window, "the tab says it", |w| w.query_by_label_contains("Relié : Claude peut s'en servir").is_some());
    assert!(window.query_by_label("Ouvrir Blender").is_none());

    // Claude's tools reach it.
    let mcp = atelier::mcp::Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: world.atelier.blender_port };
    assert_eq!(mcp.run_tool("blender_scene", &json!({}))["objects"][0]["name"], "Cube");
    assert_eq!(mcp.run_tool("blender_run", &json!({"code": "print(1)"}))["result"], "ran\n");

    // Closed, then opened again: the add-on is already in.
    close_blender(&world);
    fs::remove_file(&copy).unwrap();
    wait_for(&mut window, "closed", |w| w.query_by_label("Ouvrir Blender").is_some());
    click(&mut window, "Ouvrir Blender");
    wait_for(&mut window, "linked again", |w| w.query_by_label("Blender est relié").is_some());
    assert!(!copy.exists(), "not put in twice");
    click(&mut window, "C'est fait");
    close_blender(&world);
}

#[test]
fn without_blender_there_is_nothing_to_open() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "Blender's card", |w| w.query_by_label_contains("Blender n'est pas installé").is_some());
    assert!(window.query_by_label("Ouvrir Blender").is_none());
    assert!(world.atelier.open_blender().is_err());
}

#[test]
fn a_blender_that_does_not_start_says_so_and_can_be_tried_again() {
    let _guard = one_at_a_time();
    let world = World::broken_blender();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "Blender's card", |w| w.query_by_label_contains("Blender est fermé").is_some());
    click(&mut window, "Ouvrir Blender");
    wait_for(&mut window, "the problem", |w| w.query_by_label("Réessayer").is_some());
    window.get_by_label("Module de l'Ai-telier ajouté : en attente");
    assert!(window.query_all_by_label_contains("Blender ne démarre pas").count() >= 1);
    window.get_by_label("1/3");
    assert!(world.atelier.config()["blender_addon"].is_null(), "not marked as in");
    click(&mut window, "Réessayer");
    wait_for(&mut window, "the problem again", |w| w.query_by_label("Réessayer").is_some());
    click(&mut window, "Continuer sans attendre");
    assert!(window.query_by_label_contains("Mise en route de Blender").is_none());
    wait_for(&mut window, "the tab says it", |w| w.query_by_label_contains("Blender ne démarre pas").is_some());
}

/// The label of the Blender panel's picture, while it shows one.
fn blender_picture(window: &Harness<'_, App>) -> Option<u64> {
    window.query_by_label_contains("Vue de Blender, image ")?;
    (1..2000).find(|n| window.query_by_label(&format!("Vue de Blender, image {n}")).is_some())
}

/// Waits for a picture newer than `seen`, and gives its number.
fn newer_picture(window: &mut Harness<'_, App>, what: &str, seen: u64) -> u64 {
    wait_for(window, what, |w| blender_picture(w).is_some_and(|n| n > seen));
    blender_picture(window).unwrap()
}

#[test]
fn the_blender_panel_shows_the_scene_and_follows_it() {
    let _guard = one_at_a_time();
    let world = World::blender();
    let scene = world.atelier.blender_scene();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "Blender's card", |w| w.query_by_label("Voir Blender ici").is_some());
    click(&mut window, "Voir Blender ici");

    // Blender starts without a window, and its scene shows in a panel.
    let first = newer_picture(&mut window, "the first picture", 0);
    assert!(world.atelier.hidden_blender_alive());
    window.get_by_label("Claude y construit ce que tu lui demandes");
    assert!(window.query_by_label("Commencer : Session libre").is_none(), "the sessions' page, to see it");
    click(&mut window, "Connexions");
    wait_for(&mut window, "the card says where it is", |w| w.query_by_label_contains("Ouvert dans l'Ai-telier, sans fenêtre").is_some());
    assert!(window.query_by_label("Voir Blender ici").is_none(), "already on show");
    click(&mut window, "Travail");
    let place = window.state().pane_places().into_iter().find(|(p, _)| *p == atelier::ui::Pane::Blender).expect("on show").1;

    // A change made by Claude is seen at once, and saved.
    let mcp = atelier::mcp::Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: world.atelier.blender_port };
    assert_eq!(mcp.run_tool("blender_run", &json!({"code": "make()"}))["result"], "ran\n");
    let changed = newer_picture(&mut window, "the change", first);
    assert_eq!(fs::read_to_string(&scene).unwrap(), "1", "saved after the change");

    // Turned with the pointer, then put back. An open hand over it, closed while it turns.
    assert!(window.query_by_label("Recentrer").is_none(), "seen from its usual side");
    let cursor = |w: &Harness<'_, App>| w.output().platform_output.cursor_icon;
    let (from, to) = (place.center(), place.center() + egui::vec2(60.0, 20.0));
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    window.event(egui::Event::PointerMoved(from));
    window.step();
    window.step();
    assert_eq!(cursor(&window), egui::CursorIcon::Grab, "a hand, ready to take it");
    window.event(button(from, true));
    window.step();
    assert_eq!(cursor(&window), egui::CursorIcon::Grabbing, "taken as soon as pressed");
    for part in [0.1, 0.5, 0.9, 1.0] {
        window.event(egui::Event::PointerMoved(from + (to - from) * part));
        window.step();
        assert_eq!(cursor(&window), egui::CursorIcon::Grabbing, "held while it turns");
    }
    window.event(button(to, false));
    window.step();
    window.step();
    assert_eq!(cursor(&window), egui::CursorIcon::Grab, "let go: open again");
    let turned = newer_picture(&mut window, "the turned scene", changed);
    click(&mut window, "Recentrer");
    newer_picture(&mut window, "the usual side again", turned);
    assert!(window.query_by_label("Recentrer").is_none());

    // Closed: Blender stops with the panel.
    click(&mut window, "Fermer");
    wait_for(&mut window, "the panel gone", |w| w.query_by_label_contains("Vue de Blender").is_none() && w.query_by_label("Commencer : Session libre").is_some());
    wait_until(&mut window, "Blender stopped", || !world.atelier.hidden_blender_alive() && !atelier::blender::answers(world.atelier.blender_port));

    // Opened again, it finds its scene as it was.
    click(&mut window, "Connexions");
    wait_for(&mut window, "Blender's card", |w| w.query_by_label("Voir Blender ici").is_some());
    click(&mut window, "Voir Blender ici");
    newer_picture(&mut window, "the picture again", 0);
    assert_eq!(mcp.run_tool("blender_scene", &json!({}))["object_count"], 2, "the change kept");
}

#[test]
fn a_new_scene_is_asked_for_first() {
    let _guard = one_at_a_time();
    let world = World::blender();
    let mut window = world.window();
    world.atelier.show_blender().unwrap();
    let first = newer_picture(&mut window, "the first picture", 0);
    click(&mut window, "Nouvelle scène");
    window.get_by_label_contains("Tout ce qui est dans la scène de Blender sera effacé");
    click(&mut window, "Annuler");
    assert_eq!(atelier::blender::changes(world.atelier.blender_port).unwrap(), 0, "nothing done");
    click(&mut window, "Nouvelle scène");
    click(&mut window, "Oui");
    newer_picture(&mut window, "the new scene", first);
    assert_eq!(atelier::blender::changes(world.atelier.blender_port).unwrap(), 1);
}

#[test]
fn the_scene_moves_to_blenders_window_and_back() {
    let _guard = one_at_a_time();
    let world = World::blender();
    let mut window = world.window();
    world.atelier.show_blender().unwrap();
    newer_picture(&mut window, "the first picture", 0);
    atelier::blender::command(world.atelier.blender_port, "execute_code", json!({"code": "make()"}), Duration::from_secs(5)).unwrap();

    // Its scene saved, the panel's Blender stops; Blender's window opens on that scene.
    click(&mut window, "Ouvrir dans Blender");
    wait_for(&mut window, "linked", |w| w.query_by_label("Blender est relié").is_some());
    assert!(!world.atelier.hidden_blender_alive());
    assert_eq!(fs::read_to_string(world.atelier.blender_scene()).unwrap(), "1");
    let mcp = atelier::mcp::Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: world.atelier.blender_port };
    assert_eq!(mcp.run_tool("blender_scene", &json!({}))["name"], "scene", "the window opened the panel's scene");
    click(&mut window, "C'est fait");
    wait_for(&mut window, "the panel says where it is", |w| w.query_by_label("Ouvert dans sa propre fenêtre").is_some());
    assert!(window.query_by_label_contains("Vue de Blender, image").is_none(), "no picture of a scene it does not see");

    // The window closed, the panel takes the scene back.
    close_blender(&world);
    wait_for(&mut window, "closed", |w| w.query_by_label("Blender est fermé").is_some());
    click(&mut window, "Voir ici");
    newer_picture(&mut window, "the scene back", 0);
    assert_eq!(atelier::blender::changes(world.atelier.blender_port).unwrap(), 1, "as it was left");
}

#[test]
fn a_session_opens_the_blender_panel_by_itself() {
    let _guard = one_at_a_time();
    let world = World::blender();
    let route: Arc<atelier::http::Route> = {
        let atelier = world.atelier.clone();
        Arc::new(move |method, parts, body| atelier.route(method, parts, body))
    };
    let port = atelier::http::serve(0, route).unwrap().port;
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_by_label("Commencer : Session libre").is_some(), "nothing open");

    // Claude asks Blender for its scene: Blender starts, in the panel, and answers.
    let mcp = atelier::mcp::Mcp { port, task: None, mission: false, chief: false, subagent: false, blender_port: world.atelier.blender_port };
    let scene = mcp.run_tool("blender_scene", &json!({}));
    assert_eq!(scene["objects"][0]["name"], "Cube", "{scene}");
    assert!(world.atelier.blender_pane() && world.atelier.hidden_blender_alive());
    newer_picture(&mut window, "the panel", 0);

    // Without the Ai-telier, the answer still says what to do.
    world.atelier.hide_blender();
    let alone = atelier::mcp::Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: world.atelier.blender_port };
    assert!(alone.run_tool("blender_scene", &json!({}))["error"].as_str().unwrap().contains("Ouvrir Blender"));
}

#[test]
fn without_blender_the_panel_cannot_open() {
    let _guard = one_at_a_time();
    let world = World::new();
    assert!(world.atelier.show_blender().is_err());
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_by_label("Commencer : Session libre").is_some(), "no panel");
    click(&mut window, "Connexions");
    wait_for(&mut window, "Blender's card", |w| w.query_by_label_contains("Blender n'est pas installé").is_some());
    assert!(window.query_by_label("Voir Blender ici").is_none());
}

#[test]
fn switching_tabs_quickly_never_holds_the_window() {
    let _guard = one_at_a_time();
    let world = World::made_slow(true, "none", Duration::from_millis(800));
    let mut window = world.window();
    frames(&mut window);
    let mut slowest = Duration::ZERO;
    for _ in 0..3 {
        for tab in ["Mes projets", "Modèles 3D", "Connexions", "Modèle local", "Paramètres", "Travail", "Mes projets"] {
            window.get_by_label(tab).click();
            for _ in 0..3 {
                let started = Instant::now();
                window.step();
                slowest = slowest.max(started.elapsed());
            }
        }
        std::thread::sleep(Duration::from_millis(3100)); // the project is read again
    }
    assert!(slowest < Duration::from_millis(300), "a frame took {slowest:?}");
    click(&mut window, "Ouvrir le projet Demo");
    wait_for(&mut window, "the project read meanwhile", |w| w.query_by_label_contains("Branche : main").is_some());
}

#[test]
fn nothing_takes_blenders_port_while_its_window_opens() {
    let _guard = one_at_a_time();
    let world = World::blender();
    let mut window = world.window();
    world.atelier.show_blender().unwrap();
    newer_picture(&mut window, "the first picture", 0);
    click(&mut window, "Ouvrir dans Blender");
    // Meanwhile a session asks for Blender: the panel's must not start again and take the port.
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(1500) {
        assert_eq!(world.atelier.show_blender().unwrap(), true, "the window's");
        std::thread::sleep(Duration::from_millis(50));
    }
    wait_for(&mut window, "linked", |w| w.query_by_label("Blender est relié").is_some());
    assert!(!world.atelier.hidden_blender_alive());
    let log = fs::read_to_string(world.atelier.paths.data.join("blender").join("window.log")).unwrap();
    assert!(log.contains("Blender window on") && log.contains("scene.blend"), "what it said is kept: {log}");
    click(&mut window, "C'est fait");
    close_blender(&world);
}

#[test]
fn a_window_closed_before_linking_is_said() {
    let _guard = one_at_a_time();
    let world = World::blender();
    // SAFETY: these tests run one at a time (one_at_a_time).
    unsafe { std::env::set_var("FAKE_BLENDER_CLOSE", "1") };
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Connexions");
    wait_for(&mut window, "Blender's card", |w| w.query_by_label("Ouvrir Blender").is_some());
    click(&mut window, "Ouvrir Blender");
    wait_for(&mut window, "the window closed", |w| w.query_all_by_label_contains("La fenêtre de Blender a été fermée").next().is_some());
    window.get_by_label("Réessayer");
    window.get_by_label("2/3");
    unsafe { std::env::remove_var("FAKE_BLENDER_CLOSE") };
    click(&mut window, "Réessayer");
    wait_for(&mut window, "linked", |w| w.query_by_label("Blender est relié").is_some());
    click(&mut window, "C'est fait");
    close_blender(&world);
}

#[test]
fn long_titles_are_cut_in_the_side_panel_and_shown_whole_on_rest() {
    let _guard = one_at_a_time();
    let world = World::new();
    let long = "Dans une autre discussion, dans la branche des décors, refaire tout le village";
    world.atelier.start_task(long, Some("Demo"), Vec::new(), None).unwrap();
    let title = world.atelier.state()["tasks"][0]["title"].as_str().unwrap().to_owned();
    let mut window = world.window();
    let in_side = |w: &Harness<'_, App>| w.query_all_by_label_contains("Dans une autre").filter(|n| n.rect().left() < 300.0).map(|n| n.rect()).collect::<Vec<_>>();
    wait_for(&mut window, "the task in the list", |w| !in_side(w).is_empty());
    // Cut to its room, with "…", inside the side panel: no node there carries the whole title.
    let place = in_side(&window)[0];
    assert!(place.right() <= 300.0, "inside the panel: {place:?}");
    let whole_before = window.query_all_by_label(&title).count();
    assert!(window.query_all_by_label(&title).all(|n| n.rect().left() >= 300.0), "the whole title only outside the panel");

    // Resting on it shows it whole.
    window.event(egui::Event::PointerMoved(place.center()));
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(1600) {
        window.step();
        std::thread::sleep(Duration::from_millis(30));
    }
    frames(&mut window);
    assert!(window.query_all_by_label(&title).count() > whole_before, "shown whole: {title}");
}

/// The text of the window's big text box.
fn written(window: &Harness<'_, App>) -> String {
    window.get_all_by_role(Role::MultilineTextInput).next().and_then(|n| n.value()).unwrap_or_default()
}

#[test]
fn a_new_task_can_be_dictated() {
    let _guard = one_at_a_time();
    let world = World::new();
    fake_whisper(&world, "fais une épée\n[BLANK_AUDIO]\n");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    frames(&mut window);
    click(&mut window, "Nouvelle tâche");
    window.get_all_by_role(Role::MultilineTextInput).next().unwrap().focus();
    frames(&mut window);
    window.get_all_by_role(Role::MultilineTextInput).next().unwrap().type_text("Pour le jeu :");
    frames(&mut window);
    assert_eq!(written(&window), "Pour le jeu :");

    click(&mut window, "Dicter");
    assert_eq!(atelier.dictation_stage("dialog"), Some("listening"));
    window.get_by_label("J'écoute… reclique quand tu as fini.");
    click(&mut window, "Lancer");
    assert!(atelier.state()["tasks"].as_array().unwrap().is_empty(), "nothing launched before the words are in");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage("dialog").is_none());
    frames(&mut window);
    assert_eq!(written(&window), "Pour le jeu : fais une épée", "added after what was typed, without the noise");
    assert!(window.get_all_by_role(Role::MultilineTextInput).next().is_some(), "the window stays, for the player to read it");
    assert!(atelier.terminals().is_empty(), "no session got the words");
    atelier.shutdown();
}

#[test]
fn a_new_agent_and_a_new_mission_can_be_dictated_too() {
    let _guard = one_at_a_time();
    let world = World::new();
    fake_whisper(&world, "corrige le saut");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    frames(&mut window);
    click(&mut window, "Nouvel agent local");
    click(&mut window, "Dicter");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the agent's", || atelier.dictation_stage("dialog").is_none());
    frames(&mut window);
    assert_eq!(written(&window), "corrige le saut");
    click(&mut window, "Annuler");

    click(&mut window, "Nouveau super agent");
    click(&mut window, "Dicter");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the mission's", || atelier.dictation_stage("dialog").is_none());
    frames(&mut window);
    assert_eq!(written(&window), "corrige le saut");
    atelier.shutdown();
}

#[test]
fn closing_the_window_stops_its_dictation() {
    let _guard = one_at_a_time();
    let world = World::new();
    fake_whisper(&world, "rien de tout ça");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    frames(&mut window);
    click(&mut window, "Nouvelle tâche");
    click(&mut window, "Dicter");
    click(&mut window, "Annuler");
    wait_until(&mut window, "stopped", || atelier.dictation_stage("dialog").is_none());
    frames(&mut window);
    click(&mut window, "Nouvelle tâche");
    assert_eq!(written(&window), "", "what was said went nowhere");
    // The microphone is free again, for a session or a window.
    click(&mut window, "Dicter");
    assert_eq!(atelier.dictation_stage("dialog"), Some("listening"));
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage("dialog").is_none());
    atelier.shutdown();
}

/// A second project, Site, in a folder of its own; Demo stays the one in use.
fn second_project(world: &World) -> PathBuf {
    let folder = world.top.join("site");
    fs::create_dir_all(&folder).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["config", "user.name", "T"], vec!["config", "user.email", "t@t"]] {
        git(&args, &folder).unwrap();
    }
    fs::write(folder.join("index.html"), "hi").unwrap();
    git(&["add", "-A"], &folder).unwrap();
    git(&["commit", "-q", "-m", "start"], &folder).unwrap();
    world.atelier.add_project("Site", &folder.to_string_lossy(), "", false, false).unwrap();
    world.atelier.change_setting("project", "Demo").unwrap();
    folder
}

#[test]
fn the_projects_page_sorts_the_projects_in_categories() {
    let _guard = one_at_a_time();
    let world = World::new();
    second_project(&world);
    world.atelier.set_project_category("Site", "Sites").unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    wait_for(&mut window, "the cards", |w| w.query_by_label("Tous · 2").is_some());
    assert!(window.query_by_label("Sites · 1").is_some() && window.query_by_label("Autres · 1").is_some());
    assert!(window.query_by_label("Jeux · 0").is_none(), "only the categories that hold something");
    wait_for(&mut window, "each card's branch", |w| w.query_all_by_label("main · propre").count() == 2);
    assert_eq!(window.get_all_by_label("aucun modèle").count(), 2);
    assert!(window.query_by_label("Actif").is_some(), "Demo is in use");
    assert_eq!(window.get_all_by_label("Rendre actif").count(), 1);

    // One category at a time.
    click(&mut window, "Sites · 1");
    assert_eq!(window.get_all_by_label("Retirer").count(), 1, "Site's card only");
    assert!(window.query_by_label("Actif").is_none());
    click(&mut window, "Tous · 2");
    assert_eq!(window.get_all_by_label("Retirer").count(), 2);

    // Another made the one in use, from its card.
    click(&mut window, "Rendre actif");
    assert_eq!(world.atelier.active_project().as_deref(), Some("Site"));
    wait_for(&mut window, "the bar follows", |w| w.query_by_label("Projet : Site").is_some());

    // A category changed elsewhere shows at once.
    world.atelier.set_project_category("Demo", "Prototypes").unwrap();
    wait_for(&mut window, "the new category", |w| w.query_by_label("Prototypes · 1").is_some());
}

#[test]
fn the_project_is_changed_from_the_top_of_the_bar() {
    let _guard = one_at_a_time();
    let world = World::new();
    second_project(&world);
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Projet : Demo");
    wait_for(&mut window, "the list", |w| w.query_by_label("Tous mes projets…").is_some());
    click(&mut window, "Site");
    assert_eq!(world.atelier.active_project().as_deref(), Some("Site"));
    wait_for(&mut window, "the bar follows", |w| w.query_by_label("Projet : Site").is_some());
    click(&mut window, "Projet : Site");
    click(&mut window, "Tous mes projets…");
    wait_for(&mut window, "the projects page", |w| w.query_by_label("Tous · 2").is_some());
}

/// A model as Blender saves it, with a small picture.
fn saved_model(project: &std::path::Path, name: &str, title: &str, updated: f64) {
    let folder = project.join("art").join("3d").join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(format!("{name}.blend")), "blend").unwrap();
    fs::write(folder.join(format!("{name}.fbx")), "fbx").unwrap();
    fs::write(folder.join("meta.json"), json!({"title": title, "updated": updated, "triangles": 12, "materials": 2}).to_string()).unwrap();
    let file = fs::File::create(folder.join("preview.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 8, 8);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&[200u8; 8 * 8 * 4]).unwrap();
}

#[test]
fn the_models_page_shows_the_project_s_models_or_all() {
    let _guard = one_at_a_time();
    let world = World::blender();
    let site = second_project(&world);
    saved_model(&world.repo, "epee_longue", "Épée longue", 2000.0);
    saved_model(&world.repo, "banc", "Banc public", 1000.0);
    saved_model(&site, "logo", "Logo en 3D", 3000.0);
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Modèles 3D");
    wait_for(&mut window, "the models", |w| w.query_by_label("Modèle : Épée longue").is_some());
    assert!(window.query_by_label("Demo · 2").is_some() && window.query_by_label("Tout · 3").is_some());
    assert!(window.query_by_label("Modèle : Logo en 3D").is_none(), "another project's");
    let sword = window.get_by_label("Modèle : Épée longue").rect();
    let bench = window.get_by_label("Modèle : Banc public").rect();
    assert!(sword.left() < bench.left(), "the newest first");
    assert!(window.query_by_label("12 triangles").is_some() && window.query_by_label("2 matériaux").is_some(), "the first one in detail");
    assert!(window.query_by_label("FBX prêt pour Studio").is_some());

    click(&mut window, "Tout · 3");
    assert!(window.query_by_label("Modèle : Logo en 3D").is_some());
    window.get_by_role(Role::TextInput).focus();
    frames(&mut window);
    window.get_by_role(Role::TextInput).type_text("banc");
    frames(&mut window);
    assert!(window.query_by_label("Modèle : Banc public").is_some());
    assert!(window.query_by_label("Modèle : Épée longue").is_none() && window.query_by_label("Modèle : Logo en 3D").is_none(), "only what is looked for");

    // Seen in 3D: in the Blender panel, next to the sessions.
    click(&mut window, "Modèle : Banc public");
    click(&mut window, "Voir en 3D");
    wait_until(&mut window, "the panel", || world.atelier.blender_pane());
    assert_eq!(fs::read_to_string(world.atelier.blender_scene()).unwrap(), "blend", "the panel's scene is the model");
    assert!(window.query_by_label("Commencer : Session libre").is_none());
    world.atelier.hide_blender();
}

#[test]
fn the_light_theme_is_chosen_from_the_bar_and_kept() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    assert!(!atelier::theme::is_light(), "dark at first");
    let dark = atelier::theme::PANEL();
    click(&mut window, "Thème clair");
    frames(&mut window);
    assert!(atelier::theme::is_light());
    assert_eq!(world.atelier.config()["settings"]["theme"], "light", "kept for the next start");
    let light = atelier::theme::PANEL();
    assert!(light.r() > 200 && light.r() < 240, "light, but never a white that dazzles: {light:?}");
    assert!(atelier::theme::TEXT().r() < 80, "dark words on it");
    assert_ne!(dark, light);
    click(&mut window, "Thème sombre");
    frames(&mut window);
    assert!(!atelier::theme::is_light());
    settings(&mut window, "Apparence");
    click(&mut window, "Clair et doux");
    frames(&mut window);
    assert!(atelier::theme::is_light(), "from the settings too");
    world.atelier.change_setting("theme", "dark").unwrap();
    std::thread::sleep(Duration::from_millis(1100)); // the window reads the state every second
    frames(&mut window);
    assert!(!atelier::theme::is_light());
    assert!(world.atelier.change_setting("theme", "pink").is_err());
}

#[test]
fn the_bar_keeps_the_rest_folded_away() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_by_label("Session libre").is_some(), "a free session in one click");
    for folded in ["Nouvel agent local", "Ajouter un compte", "Compte"] {
        assert!(window.query_by_label(folded).is_none(), "{folded} folded");
    }
    window.get_by_label("Autres façons de commencer").click();
    frames(&mut window);
    assert!(window.query_by_label("Nouveau super agent").is_some() && window.query_by_label("Nouvel agent local").is_some());
    window.get_by_label("Réglages des sessions").click();
    frames(&mut window);
    assert!(window.query_by_label("Compte").is_some() && window.query_by_label("Ajouter un compte").is_some(), "unfolded under its line");
}

#[test]
fn a_project_s_page_lists_its_discussions_and_goes_back() {
    let _guard = one_at_a_time();
    let world = World::new();
    second_project(&world);
    let first = world.atelier.start_task("Fix the jump", Some("Demo"), Vec::new(), None).unwrap();
    world.atelier.start_task("Make the shop", Some("Demo"), Vec::new(), None).unwrap();
    world.atelier.start_task("A page for the site", Some("Site"), Vec::new(), None).unwrap();
    world.atelier.close_task(first["id"].as_str().unwrap()).unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    wait_for(&mut window, "the cards", |w| w.query_by_label("2 discussions · 1 ouverte").is_some());
    click(&mut window, "Ouvrir le projet Demo");
    assert!(window.query_by_label("Discussion : Fix the jump").is_some() && window.query_by_label("Discussion : Make the shop").is_some());
    assert!(window.query_by_label("Discussion : A page for the site").is_none(), "only this project's");
    let open = window.get_by_label("Discussion : Make the shop").rect().top();
    let closed = window.get_by_label("Discussion : Fix the jump").rect().top();
    assert!(open < closed, "the open ones first");

    // Back with Escape, then forward again and into a discussion: it starts again.
    window.key_press(egui::Key::Escape);
    frames(&mut window);
    assert!(window.query_by_label("Discussion : Fix the jump").is_none(), "back to the cards");
    assert!(window.query_by_label("Ouvrir le projet Site").is_some());
    click(&mut window, "Ouvrir le projet Demo");
    click(&mut window, "Discussion : Fix the jump");
    wait_until(&mut window, "its session again", || world.atelier.state()["tasks"].as_array().unwrap().iter().any(|t| t["id"] == first["id"] && t["running"] == true));
    assert!(window.query_by_label("Commencer : Session libre").is_none() && window.query_by_label("Discussion : Fix the jump").is_none(), "on the sessions' page");
    // The way back leads to the project's page.
    window.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowLeft);
    frames(&mut window);
    assert!(window.query_by_label("Discussion : Fix the jump").is_some(), "back where it was");
    world.atelier.shutdown();
}

#[test]
fn a_discussion_is_renamed_and_deleted_from_its_row() {
    let _guard = one_at_a_time();
    let world = World::new();
    let first = world.atelier.start_task("Fix the jump", Some("Demo"), Vec::new(), None).unwrap();
    let second = world.atelier.start_task("Make the shop", Some("Demo"), Vec::new(), None).unwrap();
    let ident = |task: &serde_json::Value| task["id"].as_str().unwrap().to_owned();
    let branch = |task: &serde_json::Value| git(&["branch", "--list", task["branch"].as_str().unwrap()], &world.repo).unwrap();
    let listed = |id: &str| world.atelier.state()["tasks"].as_array().unwrap().iter().any(|t| t["id"] == id);
    world.atelier.close_task(&ident(&first)).unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    click(&mut window, "Ouvrir le projet Demo");

    // Both buttons are inside the row, side by side at its right end.
    let row = window.get_by_label("Discussion : Fix the jump").rect();
    let (pen, bin) = (window.get_by_label("Renommer : Fix the jump").rect(), window.get_by_label("Supprimer : Fix the jump").rect());
    assert!(row.contains_rect(pen) && row.contains_rect(bin) && pen.right() <= bin.left(), "{row:?} {pen:?} {bin:?}");

    // Renamed, without opening it.
    click(&mut window, "Renommer : Fix the jump");
    let field = window.get_by_label("Nom de la session");
    field.focus();
    field.type_text(" higher");
    frames(&mut window);
    click(&mut window, "Renommer");
    wait_for(&mut window, "the new name", |w| w.query_by_label("Discussion : Fix the jump higher").is_some());
    assert_eq!(world.atelier.task_view(&ident(&first)).unwrap()["running"], false, "the click did not open it");

    // Given up: nothing goes.
    click(&mut window, "Supprimer : Fix the jump higher");
    click(&mut window, "Annuler");
    assert!(listed(&ident(&first)));

    // Deleted: its branch stays unless asked.
    click(&mut window, "Supprimer : Fix the jump higher");
    assert!(window.query_by_label("Sa branche reste dans le projet, avec ses commits.").is_some());
    click(&mut window, "Supprimer");
    wait_until(&mut window, "it is gone", || !listed(&ident(&first)));
    wait_for(&mut window, "its row gone", |w| w.query_by_label("Discussion : Fix the jump higher").is_none());
    assert!(!branch(&first).trim().is_empty(), "its branch stays");
    assert!(listed(&ident(&second)), "the other one is not touched");

    // An open one, with a file not committed: said before, then all goes with the box ticked.
    let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap()).unwrap();
    let copy = PathBuf::from(saved[0]["folder"].as_str().unwrap());
    fs::write(copy.join("shop.lua"), "return {}").unwrap();
    click(&mut window, "Supprimer : Make the shop");
    assert!(window.query_by_label("1 fichier modifié sans commit sera perdu.").is_some());
    click(&mut window, "Supprimer aussi sa branche");
    click(&mut window, "Supprimer");
    wait_until(&mut window, "its copy and branch gone", || !listed(&ident(&second)) && !copy.exists() && branch(&second).trim().is_empty());
    assert!(world.atelier.terminals().is_empty(), "its session stopped");
    world.atelier.shutdown();
}

#[test]
fn a_finished_discussion_is_put_away_and_comes_back() {
    let _guard = one_at_a_time();
    let world = World::new();
    let first = world.atelier.start_task("Fix the jump", Some("Demo"), Vec::new(), None).unwrap();
    world.atelier.start_task("Make the shop", Some("Demo"), Vec::new(), None).unwrap();
    let ident = first["id"].as_str().unwrap().to_owned();
    let view = || world.atelier.task_view(&ident).unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    click(&mut window, "Ouvrir le projet Demo");
    assert!(window.query_by_label("Archives : 1 discussion terminée").is_none(), "no empty place for them");
    let tools: Vec<egui::Rect> = ["Terminer", "Renommer", "Supprimer"].iter().map(|verb| window.get_by_label(&format!("{verb} : Fix the jump")).rect()).collect();
    assert!(tools[0].right() <= tools[1].left() && tools[1].right() <= tools[2].left(), "{tools:?}");

    // Finished: closed, off the list, and everything of it kept. One at work asks first.
    click(&mut window, "Terminer : Fix the jump");
    if window.query_by_label("Oui").is_some() {
        click(&mut window, "Annuler");
        assert!(view()["running"] == true && view()["finished"].is_null(), "given up: it goes on");
        click(&mut window, "Terminer : Fix the jump");
    }
    if window.query_by_label("Oui").is_some() {
        click(&mut window, "Oui");
    }
    wait_for(&mut window, "put away under the list", |w| w.query_by_label("Archives : 1 discussion terminée").is_some());
    assert!(window.query_by_label("Discussion : Fix the jump").is_none(), "folded away");
    assert!(window.query_by_label("Discussion : Make the shop").is_some());
    assert_eq!(view()["running"], false);
    assert!(view()["finished"].is_number());
    assert_eq!(world.atelier.terminals().len(), 1, "only its own session stopped");
    assert!(git(&["branch", "--list", first["branch"].as_str().unwrap()], &world.repo).unwrap().contains(&ident), "its branch stays");
    assert!(fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap().contains("\"finished\""), "kept for the next start");
    assert!(window.query_by_label("1 discussion en pause ›").is_none(), "not counted as paused");

    // Its bar is as wide as the rows, under them; unfolded, a click opens the discussion again.
    let (row, bar) = (window.get_by_label("Discussion : Make the shop").rect(), window.get_by_label("Archives : 1 discussion terminée").rect());
    assert!(bar.top() >= row.bottom() && bar.left() == row.left() && bar.right() == row.right(), "{row:?} {bar:?}");
    click(&mut window, "Archives : 1 discussion terminée");
    let filed = window.get_by_label("Discussion : Fix the jump").rect();
    assert!(filed.height() < row.height() && filed.left() > row.left() + 20.0 && filed.right() == row.right(), "smaller, to the right: {filed:?} {row:?}");
    click(&mut window, "Discussion : Fix the jump");
    wait_until(&mut window, "its session again", || view()["running"] == true);
    window.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowLeft);
    wait_for(&mut window, "among the open ones", |w| w.query_by_label("Archives : 1 discussion terminée").is_none() && w.query_by_label("Discussion : Fix the jump").is_some());
    // Closed, it is put away still, and the bar is as it was left.
    world.atelier.close_task(&ident).unwrap();
    wait_for(&mut window, "put away again", |w| w.query_by_label("Archives : 1 discussion terminée").is_some());
    assert!(window.query_by_label("Discussion : Fix the jump").is_some());
    click(&mut window, "Archives : 1 discussion terminée");
    assert!(window.query_by_label("Discussion : Fix the jump").is_none(), "folded");
    click(&mut window, "Archives : 1 discussion terminée");
    click(&mut window, "Remettre en cours : Fix the jump");
    wait_for(&mut window, "back with the others", |w| w.query_by_label("Terminer : Fix the jump").is_some() && w.query_by_label("Archives : 1 discussion terminée").is_none());
    assert!(view()["finished"].is_null());
    assert!(window.query_by_label("1 discussion en pause ›").is_some());
    world.atelier.shutdown();
}

#[test]
fn paused_free_sessions_have_their_buttons_in_sight() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    for count in 1..=2 {
        click(&mut window, "Session libre");
        wait_until(&mut window, "the session", || world.cli_runs().len() >= count);
    }
    for terminal in world.atelier.terminals() {
        world.atelier.close_terminal(&terminal.id);
    }
    wait_for(&mut window, "both paused", |w| w.query_by_label("Supprimer : Session libre 1").is_some() && w.query_by_label("Supprimer : Session libre 2").is_some());
    let (name, check, bin) = (window.get_by_label("Session libre 1").rect(), window.get_by_label("Terminer : Session libre 1").rect(), window.get_by_label("Supprimer : Session libre 1").rect());
    assert!(name.right() <= check.left() && check.right() <= bin.left() + 2.1, "{name:?} {check:?} {bin:?}");
    assert!((check.center().y - name.center().y).abs() < 4.0, "on its line: {name:?} {check:?}");

    let names = || world.atelier.state()["free_sessions"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    click(&mut window, "Supprimer : Session libre 1");
    assert_eq!(names(), ["Session libre 2"], "only that one goes");
    assert!(world.atelier.terminals().is_empty(), "the click did not open it");
    click(&mut window, "Terminer : Session libre 2");
    wait_for(&mut window, "in the archives", |w| w.query_by_label("Archives · 1").is_some() && w.query_by_label("Sessions libres en pause").is_none());
    assert_eq!(names(), ["Session libre 2"], "kept");
    world.atelier.shutdown();
}

#[test]
fn a_finished_session_libre_is_put_away_too() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Session libre");
    wait_until(&mut window, "the session", || !world.cli_runs().is_empty());
    wait_for(&mut window, "its line in the bar", |w| w.query_all_by_label("Session libre 1").any(|n| n.rect().width() > 1.0 && n.rect().left() < 250.0));
    // Its line in the bar, the one furthest left.
    frames(&mut window);
    window.get_all_by_label("Session libre 1").min_by(|a, b| a.rect().left().total_cmp(&b.rect().left())).expect("listed by its name").click_secondary();
    frames(&mut window);
    click(&mut window, "Marquer comme terminée");
    wait_for(&mut window, "put away", |w| w.query_by_label("Archives · 1").is_some());
    assert!(world.atelier.terminals().is_empty(), "its program stopped");
    assert!(window.query_by_label("Sessions libres en pause").is_none());
    click(&mut window, "Archives · 1");
    wait_for(&mut window, "its line", |w| w.query_by_label("Session libre 1").is_some());
    std::thread::sleep(Duration::from_millis(300));
    frames(&mut window);
    window.get_by_label("Session libre 1").click_secondary();
    frames(&mut window);
    click(&mut window, "Remettre en cours");
    wait_for(&mut window, "paused with the others", |w| w.query_by_label("Sessions libres en pause").is_some() && w.query_by_label("Archives · 1").is_none());
    assert_eq!(world.atelier.state()["free_sessions"].as_array().unwrap().len(), 1);
    world.atelier.shutdown();
}

#[test]
fn a_free_session_starts_from_the_bar_in_one_click() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    window.get_by_label("Session libre").click();
    frames(&mut window);
    wait_until(&mut window, "its session", || !world.atelier.terminals().is_empty());
    assert!(window.query_by_label("Commencer : Session libre").is_none() && window.query_by_label("Tous · 1").is_none(), "shown at once");
    world.atelier.shutdown();
}

#[test]
fn the_bar_shows_what_is_open_and_leads_to_what_is_paused() {
    let _guard = one_at_a_time();
    let world = World::new();
    let first = world.atelier.start_task("Fix the jump", Some("Demo"), Vec::new(), None).unwrap();
    world.atelier.start_task("Make the shop", Some("Demo"), Vec::new(), None).unwrap();
    world.atelier.close_task(first["id"].as_str().unwrap()).unwrap();
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_all_by_label("Make the shop").next().is_some(), "open: in the bar");
    assert!(window.query_by_label("Fix the jump").is_none(), "paused: not with the open ones");
    assert!(window.query_by_label("Discussion récente : Fix the jump").is_some(), "but with the recent ones");
    assert!(window.query_by_label("Discussion récente : Make the shop").is_none(), "open: listed once");
    click(&mut window, "1 discussion en pause ›");
    assert!(window.query_by_label("Discussion : Fix the jump").is_some(), "in its project's page");
    world.atelier.shutdown();
}

#[test]
fn the_bar_leads_to_the_last_projects_and_discussions() {
    let _guard = one_at_a_time();
    let world = World::new();
    for title in ["One", "Two", "Three", "Four", "Five"] {
        let task = world.atelier.start_task(title, Some("Demo"), Vec::new(), None).unwrap();
        world.atelier.close_task(task["id"].as_str().unwrap()).unwrap();
    }
    let mut window = world.window();
    frames(&mut window);
    assert_eq!(window.query_all_by_label_contains("Discussion récente : ").count(), 4, "four at most");
    click(&mut window, "Projet récent : Demo");
    assert!(window.query_by_label("Discussion : Five").is_some(), "the project's page");
    let shown = window.query_all_by_label_contains("Discussion récente : ").next().unwrap();
    shown.scroll_to_me();
    shown.click();
    wait_until(&mut window, "its session again", || world.atelier.terminals().len() == 1);
    world.atelier.shutdown();
}

#[test]
fn the_recent_discussions_are_those_of_the_project_at_the_top_of_the_bar() {
    let _guard = one_at_a_time();
    let world = World::new();
    second_project(&world);
    for (title, project) in [("Fix the jump", "Demo"), ("Write the page", "Site")] {
        let task = world.atelier.start_task(title, Some(project), Vec::new(), None).unwrap();
        world.atelier.close_task(task["id"].as_str().unwrap()).unwrap();
    }
    world.atelier.change_setting("project", "Demo").unwrap();
    let mut window = world.window();
    frames(&mut window);
    let only = |w: &Harness<'_, App>, shown: &str, hidden: &str| {
        w.query_by_label(&format!("Discussion récente : {shown}")).is_some() && w.query_by_label(&format!("Discussion récente : {hidden}")).is_none()
    };
    assert!(only(&window, "Fix the jump", "Write the page"), "the active project's");
    click(&mut window, "Projet récent : Site");
    wait_for(&mut window, "those of the project clicked", |w| only(w, "Write the page", "Fix the jump"));
    assert!(window.query_by_label("Projet : Site").is_some(), "named at the top of the bar");
    assert_eq!(world.atelier.active_project().as_deref(), Some("Site"));
    click(&mut window, "Projet récent : Demo");
    wait_for(&mut window, "back to the first's", |w| only(w, "Fix the jump", "Write the page"));
    world.atelier.change_setting("project", "Site").unwrap();
    click(&mut window, "Mes projets");
    wait_for(&mut window, "the new active project's", |w| only(w, "Write the page", "Fix the jump"));
    world.atelier.shutdown();
}

#[test]
fn the_bar_shows_only_what_runs_in_the_project_at_its_top() {
    let _guard = one_at_a_time();
    let world = World::new();
    second_project(&world);
    for (open, paused, project) in [("Fix the jump", "Old jump", "Demo"), ("Write the page", "Old page", "Site")] {
        world.atelier.start_task(open, Some(project), Vec::new(), None).unwrap();
        let task = world.atelier.start_task(paused, Some(project), Vec::new(), None).unwrap();
        world.atelier.close_task(task["id"].as_str().unwrap()).unwrap();
    }
    world.atelier.open_free_session("claude").unwrap();
    let mut window = world.window();
    click(&mut window, "Connexions"); // a page that names no session
    let only = |w: &Harness<'_, App>, shown: &str, hidden: &str| {
        w.query_all_by_label(shown).next().is_some() && w.query_all_by_label(hidden).next().is_none()
            && w.query_by_label("1 discussion en pause ›").is_some() && w.query_all_by_label("Session libre 1").next().is_some()
    };
    wait_for(&mut window, "the first project's", |w| only(w, "Fix the jump", "Write the page"));
    click(&mut window, "Projet : Demo");
    click(&mut window, "Site");
    wait_for(&mut window, "the other's, chosen at the top", |w| only(w, "Write the page", "Fix the jump"));
    click(&mut window, "Projet récent : Demo");
    wait_for(&mut window, "the first's again, from the recent ones", |w| only(w, "Fix the jump", "Write the page"));
    world.atelier.shutdown();
}

#[test]
fn ctrl_k_finds_a_discussion_a_project_or_a_page() {
    let _guard = one_at_a_time();
    let world = World::new();
    let first = world.atelier.start_task("Make the weapon shop", Some("Demo"), Vec::new(), None).unwrap();
    world.atelier.close_task(first["id"].as_str().unwrap()).unwrap();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    window.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    frames(&mut window);
    assert!(window.query_by_label("Aller à : Demo").is_some(), "the projects at once");
    window.get_by_role(Role::TextInput).type_text("weapon");
    frames(&mut window);
    assert!(window.query_by_label("Aller à : Demo").is_none(), "only what fits");
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    wait_until(&mut window, "the discussion again", || world.atelier.state()["tasks"][0]["running"] == true);
    assert!(window.query_by_label_contains("Aller à").is_none(), "closed once gone");

    // A page by its name, with the arrows; Escape closes without going anywhere.
    click(&mut window, "Rechercher");
    window.get_by_role(Role::TextInput).type_text("para");
    frames(&mut window);
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    assert!(window.query_by_label("Réglages : Apparence").is_some(), "the settings page");
    click(&mut window, "Rechercher");
    window.key_press(egui::Key::Escape);
    frames(&mut window);
    assert!(window.query_by_label_contains("Aller à").is_none());
    assert!(window.query_by_label("Réglages : Apparence").is_some(), "still there");
    world.atelier.shutdown();
}

#[test]
fn a_session_s_tab_says_its_project_and_short_title() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.start_task("Make the weapon shop", Some("Demo"), Vec::new(), None).unwrap();
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_all_by_label_contains("Make the weapon shop").count() >= 2, "the title: in the bar and on the tab");
    world.atelier.shutdown();
}

#[test]
fn the_window_opens_where_it_was_left() {
    let _guard = one_at_a_time();
    let world = World::new();
    {
        let mut window = world.window();
        frames(&mut window);
        click(&mut window, "Mes projets");
        click(&mut window, "Ouvrir le projet Demo");
    }
    assert_eq!(world.atelier.config()["settings"]["page"], "projects");
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_by_label("Nouvelle tâche ici").is_some(), "on Demo's page again");
    click(&mut window, "Modèles 3D");
    let mut window = world.window();
    frames(&mut window);
    assert!(window.query_by_label("Tout · 0").is_some(), "on the models page");
}

#[test]
fn a_project_card_rises_under_the_pointer() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    let at_rest = window.get_by_label("Demo").rect();
    window.get_by_label("Ouvrir le projet Demo").hover();
    for _ in 0..20 {
        window.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    let lit = window.get_by_label("Demo").rect();
    assert!((at_rest.top() - lit.top() - 2.0).abs() < 0.6, "up by two points: {at_rest:?} {lit:?}");
    window.hover_at(egui::pos2(1390.0, 1090.0));
    for _ in 0..20 {
        window.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!((window.get_by_label("Demo").rect().top() - at_rest.top()).abs() < 0.6, "back down once the pointer leaves");
}

#[test]
fn the_moving_background_can_be_turned_off() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    settings(&mut window, "Apparence");
    click(&mut window, "Fond animé");
    assert_eq!(world.atelier.config()["settings"]["motion"], "off", "kept");
    click(&mut window, "Fond animé");
    assert_eq!(world.atelier.config()["settings"]["motion"], "on");
    assert!(world.atelier.change_setting("motion", "fast").is_err());
}

#[test]
fn a_game_s_page_shows_its_tests_commits_docs_numbers_map_and_art() {
    let _guard = one_at_a_time();
    let world = World::roblox();
    second_project(&world);
    // A little game: a Rojo tree, two scripts that require each other, a note, a picture.
    fs::write(world.repo.join("default.project.json"), r#"{"name": "Demo", "tree": {"$className": "DataModel",
        "ReplicatedStorage": {"Shared": {"$path": "src/shared"}}, "ServerScriptService": {"Server": {"$path": "src/server"}}}}"#).unwrap();
    fs::create_dir_all(world.repo.join("src/shared")).unwrap();
    fs::create_dir_all(world.repo.join("src/server")).unwrap();
    fs::write(world.repo.join("src/shared/Arena.luau"), "return {}\n").unwrap();
    fs::write(world.repo.join("src/server/Main.server.luau"), "local Arena = require(ReplicatedStorage.Shared.Arena)\nprint(Arena)\n").unwrap();
    fs::create_dir_all(world.repo.join("docs")).unwrap();
    fs::write(world.repo.join("docs/design.md"), "# The game plan\n\n## Waves\n\n- **Three** waves\n").unwrap();
    git(&["add", "-A"], &world.repo).unwrap();
    git(&["commit", "-q", "-m", "Add the arena\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"], &world.repo).unwrap();
    fs::create_dir_all(world.repo.join("art/miniatures")).unwrap();
    fs::write(world.repo.join("art/miniatures/boss_icon.png"), atelier::view::png_from_rgba(2, 2, &[200; 16])).unwrap();

    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    wait_for(&mut window, "the cards", |w| w.query_by_label("Ouvrir le projet Demo").is_some());
    click(&mut window, "Ouvrir le projet Demo");
    for tab in ["Discussions", "Tests & diagnostics", "Commits", "Docs", "Métriques", "Carte du code", "Miniatures", "Animations", "Écrans"] {
        assert!(window.query_by_label(tab).is_some(), "{tab} is a tab of a game");
    }

    click(&mut window, "Tests & diagnostics");
    wait_for(&mut window, "no test command", |w| w.query_by_label("Aucune commande de tests pour ce projet.").is_some());

    click(&mut window, "Commits");
    wait_for(&mut window, "the commits", |w| w.query_by_label("Commit : Add the arena").is_some());
    assert!(window.query_by_label("Commit : start").is_some());
    assert!(window.query_by_label("Aujourd'hui").is_some(), "grouped by day");
    click(&mut window, "Avec Claude");
    assert!(window.query_by_label("Commit : start").is_none(), "only those written with Claude");
    click(&mut window, "Commit : Add the arena");
    wait_for(&mut window, "its files", |w| w.query_by_label("src/server/Main.server.luau").is_some());

    click(&mut window, "Docs");
    wait_for(&mut window, "the notes", |w| w.query_by_label("Note : The game plan").is_some());
    wait_for(&mut window, "the note read", |w| w.query_by_label("Waves").is_some());

    click(&mut window, "Métriques");
    wait_for(&mut window, "the numbers", |w| w.query_by_label("Lignes de code : 3").is_some());
    assert!(window.query_by_label("Commits : 2").is_some());
    assert!(window.query_by_label("Écrits avec Claude : 50 %").is_some());

    click(&mut window, "Carte du code");
    wait_for(&mut window, "the map", |w| w.query_by_label("Carte du code : 2 scripts").is_some());

    click(&mut window, "Miniatures");
    wait_for(&mut window, "the picture", |w| w.query_by_label("Pièce : boss icon").is_some());
    click(&mut window, "Animations");
    wait_for(&mut window, "nothing yet", |w| w.query_by_label("Rien dans animations pour l'instant.").is_some());

    // Another project, not a game: no map, no art; the tab shown falls back to its discussions.
    window.key_press(egui::Key::Escape);
    frames(&mut window);
    click(&mut window, "Ouvrir le projet Site");
    assert!(window.query_by_label("Carte du code").is_none() && window.query_by_label("Miniatures").is_none(), "a game's own tabs only for a game");
    assert!(window.query_by_label("Commits").is_some() && window.query_by_label("Docs").is_some());
    assert!(window.query_by_label("Discussions").is_some());
    world.atelier.shutdown();
}

#[test]
fn the_main_colour_is_chosen_in_the_settings_and_kept() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    assert_eq!(atelier::theme::accent_id(), "orange", "the usual one");
    let orange = atelier::theme::ACCENT();
    settings(&mut window, "Apparence");
    for accent in &atelier::theme::ACCENTS {
        assert!(window.query_by_label(&format!("Couleur : {}", accent.label)).is_some(), "{} offered", accent.label);
    }
    click(&mut window, "Couleur : Violet");
    frames(&mut window);
    assert_eq!(atelier::theme::accent_id(), "violet");
    assert_ne!(atelier::theme::ACCENT(), orange, "the window's colour changed");
    assert_eq!(world.atelier.state()["settings"]["accent"], "violet", "kept for next time");
    assert!(world.atelier.change_setting("accent", "plaid").is_err(), "only a known colour");
    world.atelier.change_setting("accent", "orange").unwrap();
    std::thread::sleep(Duration::from_millis(1100)); // the window reads the state every second
    frames(&mut window);
    assert_eq!(atelier::theme::accent_id(), "orange");
    assert_eq!(atelier::theme::ACCENT(), orange);
}

/// What the window asked to be drawn again for, from its own code, in the last frame.
fn own_repaints(window: &Harness<'_, App>) -> std::collections::BTreeSet<String> {
    window.ctx.repaint_causes().iter().map(|c| c.to_string()).filter(|c| c.contains("ui.rs")).collect()
}

fn put_in_front(window: &mut Harness<'_, App>, front: bool) {
    window.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().focused = Some(front);
    // Past a new page's short fade in, which asks for frames of its own.
    std::thread::sleep(Duration::from_millis(250));
    for _ in 0..30 {
        window.step();
    }
}

/// Behind other windows the aurora stops moving, so the window is not drawn
/// for it, and news from the sessions waits a little longer to be drawn.
#[test]
fn a_window_behind_the_others_stops_its_aurora_and_draws_news_less_often() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    click(&mut window, "Paramètres");
    put_in_front(&mut window, true);
    assert!(world.atelier.front.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(world.atelier.wake_delay(), Duration::from_millis(50));
    let moving = own_repaints(&window);

    put_in_front(&mut window, false);
    assert!(!world.atelier.front.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(world.atelier.wake_delay(), Duration::from_millis(150));
    let still = own_repaints(&window);
    assert!(still.is_subset(&moving), "behind, nothing new asks for frames: {still:?} / {moving:?}");
    assert_eq!(moving.difference(&still).count(), 1, "only the aurora stops: {moving:?} / {still:?}");

    // In front again, it moves again.
    put_in_front(&mut window, true);
    assert_eq!(own_repaints(&window), moving);

    // Folded away it is behind too, even with the focus.
    window.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(true);
    put_in_front(&mut window, true);
    assert!(!world.atelier.front.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(own_repaints(&window), still);
}

/// With motion off, the aurora never asks for frames, in front or not.
#[test]
fn without_motion_the_aurora_asks_for_no_frames() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.change_setting("motion", "off").unwrap();
    let mut window = world.window();
    click(&mut window, "Paramètres");
    put_in_front(&mut window, true);
    let front = own_repaints(&window);
    assert!(front.iter().all(|c| c.contains("ui.rs:")), "{front:?}");
    put_in_front(&mut window, false);
    assert_eq!(own_repaints(&window), front);
    world.atelier.change_setting("motion", "on").unwrap();
    put_in_front(&mut window, true);
    // The window reads its settings in the background: a moment later on a busy PC.
    wait_for(&mut window, "the aurora back with motion", |w| own_repaints(w).len() == front.len() + 1);
}

/// After a restart the requests are still there to read: one left waiting says it went unanswered.
#[test]
fn the_requests_of_before_a_restart_are_still_listed() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.shutdown();
    let kept = json!([
        {"id": "a", "title": "Fix the shop", "project": "Demo", "command": "make shop", "why": "", "status": "done", "asked": 1.0},
        {"id": "b", "title": "Fix the shop", "project": "Demo", "command": "make check", "why": "", "status": "waiting", "asked": 2.0}
    ]);
    fs::write(world.atelier.paths.data.join("requests.json"), kept.to_string()).unwrap();
    let again = Atelier::new(world.atelier.paths.clone(), atelier::atelier::Options { opencode: Some(vec![]), ..Default::default() });
    let mut window = Harness::builder().with_size(egui::vec2(1400.0, 1400.0)).build_ui_state(
        |ui, app: &mut App| {
            app.tick(ui.ctx());
            app.draw(ui);
        },
        App::new(again.clone(), None),
    );
    frames(&mut window);
    assert!(window.query_by_label_contains("demande(s) en attente du chef").is_none(), "nothing waits");
    settings(&mut window, "Agents");
    click(&mut window, "Leurs demandes");
    assert!(window.query_by_label("make shop").is_some() && window.query_by_label("make check").is_some());
    assert!(window.query_by_label("Demo · faite").is_some());
    assert!(window.query_by_label("Demo · sans suite").is_some());
    assert!(window.query_by_label_contains("fermé avant la réponse").is_some());
    assert!(window.query_by_label("Autoriser une fois").is_none(), "nothing to answer any more");
    again.shutdown();
}

fn tap(window: &mut Harness<'_, App>, at: egui::Pos2) {
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    window.event(egui::Event::PointerMoved(at));
    window.step();
    window.event(button(true));
    window.step();
    window.event(button(false));
    frames(window);
}

/// A drag with keys held down (Maj, Ctrl), as the player does it.
fn drag_holding(window: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2, modifiers: egui::Modifiers) {
    window.input_mut().modifiers = modifiers;
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
    window.event(egui::Event::PointerMoved(from));
    window.step();
    window.event(button(from, true));
    window.step();
    for part in [0.1, 0.5, 0.9, 1.0] {
        window.event(egui::Event::PointerMoved(from + (to - from) * part));
        window.step();
    }
    window.event(button(to, false));
    window.step();
    window.input_mut().modifiers = egui::Modifiers::NONE;
    frames(window);
}

/// The points of the map can be carried by hand, one or a whole folder, and put
/// back; the map turns round under the pointer and comes back with Recentrer.
#[test]
fn the_map_s_points_are_carried_by_hand_and_the_map_turns() {
    let _guard = one_at_a_time();
    let world = World::roblox();
    fs::write(world.repo.join("default.project.json"), r#"{"name": "Demo", "tree": {"$className": "DataModel",
        "ReplicatedStorage": {"Shared": {"$path": "src/shared"}}, "ServerScriptService": {"Server": {"$path": "src/server"}}}}"#).unwrap();
    fs::create_dir_all(world.repo.join("src/shared")).unwrap();
    fs::create_dir_all(world.repo.join("src/server")).unwrap();
    fs::write(world.repo.join("src/shared/Arena.luau"), "return {}\n").unwrap();
    fs::write(world.repo.join("src/shared/Combat.luau"), "local Arena = require(script.Parent.Arena)\nreturn {}\n").unwrap();
    fs::write(world.repo.join("src/server/Main.server.luau"), "local Arena = require(ReplicatedStorage.Shared.Arena)\nlocal Combat = require(ReplicatedStorage.Shared.Combat)\n").unwrap();
    let map = atelier::insights::code_map(&world.repo).unwrap();

    let mut window = world.window();
    frames(&mut window);
    click(&mut window, "Mes projets");
    wait_for(&mut window, "the cards", |w| w.query_by_label("Ouvrir le projet Demo").is_some());
    click(&mut window, "Ouvrir le projet Demo");
    click(&mut window, "Carte du code");
    wait_for(&mut window, "the map", |w| w.query_by_label("Carte du code : 3 scripts").is_some());
    let rect = window.get_by_label("Carte du code : 3 scripts").rect();
    // The legend names each kind there is by its symbol, and only those.
    assert!(window.query_by_label("Symbole : Serveur").is_some() && window.query_by_label("Serveur · 1").is_some());
    assert!(window.query_by_label("Symbole : Module").is_some() && window.query_by_label("Module · 2").is_some());
    assert!(window.query_by_label("Symbole : Client").is_none() && window.query_by_label("Symbole : Test").is_none());
    // Where each script is drawn, unturned: as the map lays it out, nearer ones bigger.
    let spot = |name: &str| {
        let node = map["nodes"].as_array().unwrap().iter().find(|n| n["name"] == name).unwrap();
        let [x, y, z] = ["x", "y", "z"].map(|side| node[side].as_f64().unwrap() as f32);
        let near = 3.5 / (3.5 - z).max(0.8);
        rect.center() + egui::vec2(x, y) * rect.width().min(rect.height()) / 2.0 * 0.82 * near
    };
    let empty = rect.left_top() + egui::vec2(30.0, 30.0);
    let card = |w: &Harness<'_, App>, name: &str| w.query_by_label(name).is_some() && w.query_by_label("Ouvrir le fichier").is_some();
    let (arena, combat, main) = (spot("Arena"), spot("Combat"), spot("Main"));
    for (name, at) in [("Arena", arena), ("Combat", combat), ("Main", main)] {
        tap(&mut window, at);
        assert!(card(&window, name), "{name} is drawn where the map says, at {at:?}");
        tap(&mut window, empty);
        assert!(window.query_by_label("Ouvrir le fichier").is_none(), "a tap on nothing closes the card");
    }
    assert!(window.query_by_label("Remettre les points").is_none(), "nothing moved yet");

    // One point carried: it is where it was put, and only it.
    let step = egui::vec2(-90.0, 70.0);
    drag_holding(&mut window, arena, arena + step, egui::Modifiers::NONE);
    assert!(window.query_by_label("Ouvrir le fichier").is_none(), "carrying is no click");
    tap(&mut window, arena + step);
    assert!(card(&window, "Arena"), "Arena where it was put");
    tap(&mut window, empty);
    tap(&mut window, combat);
    assert!(card(&window, "Combat"), "the others stay");
    tap(&mut window, empty);
    click(&mut window, "Remettre les points");
    assert!(window.query_by_label("Remettre les points").is_none());
    tap(&mut window, arena);
    assert!(card(&window, "Arena"), "back where the map put it");
    tap(&mut window, empty);

    // With Maj, its whole folder comes along; the server script stays.
    drag_holding(&mut window, arena, arena + step, egui::Modifiers::SHIFT);
    for (name, at) in [("Arena", arena + step), ("Combat", combat + step), ("Main", main)] {
        tap(&mut window, at);
        assert!(card(&window, name), "{name} at {at:?}");
        tap(&mut window, empty);
    }
    click(&mut window, "Remettre les points");

    // Dragged on nothing, the map turns: Main is no longer where it was, and
    // Recentrer brings it back.
    drag_holding(&mut window, empty, empty + egui::vec2(160.0, 60.0), egui::Modifiers::NONE);
    tap(&mut window, main);
    assert!(!card(&window, "Main"), "turned, the map moved under the pointer");
    tap(&mut window, empty);
    click(&mut window, "Recentrer");
    tap(&mut window, main);
    assert!(card(&window, "Main"), "Recentrer turns it back");
    world.atelier.shutdown();
}

#[test]
fn the_aesthetic_mode_shows_a_claude_session_as_a_chat() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);

    // Turned on in the settings; off, the session is its terminal.
    settings(&mut window, "Apparence");
    click(&mut window, "Mode esthétique");
    assert_eq!(world.atelier.config()["settings"]["aesthetic"], "on");
    let terminal = world.atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || terminal.prompt_box().is_some());
    window.state_mut().show_terminal(&terminal.id);
    frames(&mut window);
    wait_for(&mut window, "the empty chat", |w| w.query_by_label_contains("La conversation apparaîtra ici").is_some());

    // The conversation Claude Code writes, under its id.
    let sessions: Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let id = sessions[0]["conversation"].as_str().unwrap().to_owned();
    let folder = world.atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let line = |value: Value| format!("{value}\n");
    let user = |content: Value| line(json!({"type": "user", "message": {"role": "user", "content": content}}));
    let assistant = |blocks: Value| line(json!({"type": "assistant", "message": {"role": "assistant", "content": blocks}}));
    let mut text = user(json!("Ajoute un bouton pour tout vendre."));
    text += &assistant(json!([{"type": "text", "text": "D'accord, je regarde **la vente**."}]));
    text += &assistant(json!([{"type": "tool_use", "id": "r1", "name": "Read", "input": {"file_path": "C:/p/src/Shop.luau"}},
                              {"type": "tool_use", "id": "r2", "name": "Read", "input": {"file_path": "C:/p/src/Sell.luau"}}]));
    text += &user(json!([{"type": "tool_result", "tool_use_id": "r1", "content": "local Shop = {}"}]));
    fs::write(folder.join(format!("{id}.jsonl")), text).unwrap();
    wait_for(&mut window, "the conversation", |w| w.query_by_label("Ajoute un bouton pour tout vendre.").is_some());
    assert!(window.query_by_label_contains("la vente").is_some(), "Claude's answer");
    // The player's bubble is as wide as its words, against the right: they start well past the middle.
    let (asked, said) = (window.get_by_label("Ajoute un bouton pour tout vendre.").rect(), window.get_by_label_contains("la vente").rect());
    let line = window.get_by_label("Message à Claude").rect();
    assert!(asked.left() > line.center().x && asked.height() < 24.0, "{asked:?} {said:?} {line:?}");
    assert!(window.query_by_label("Outil : A lu 2 fichiers").is_some(), "two reads, one line");
    assert!(window.query_by_label_contains("local Shop").is_none(), "folded");
    click(&mut window, "Outil : A lu 2 fichiers");
    assert!(window.query_by_label_contains("local Shop").is_some(), "unfolded: what it read");
    assert!(window.query_by_label("C:/p/src/Sell.luau").is_some());

    // What is added later shows by itself.
    let mut file = fs::OpenOptions::new().append(true).open(folder.join(format!("{id}.jsonl"))).unwrap();
    std::io::Write::write_all(&mut file, assistant(json!([{"type": "text", "text": "C'est fait."}])).as_bytes()).unwrap();
    wait_for(&mut window, "the new answer", |w| w.query_by_label("C'est fait.").is_some());

    // Written in the chat, sent to the session.
    let field = window.get_by_label("Message à Claude");
    field.focus();
    field.type_text("show-menu please");
    window.key_press(egui::Key::Enter);
    wait_until(&mut window, "the message sent", || terminal.screen_text().contains("received:") && terminal.screen_text().contains("show-menu please"));

    // Its menu, as buttons, in French.
    wait_for(&mut window, "the menu", |w| w.query_by_label("Claude peut continuer ?").is_some());
    assert!(window.query_by_label("Oui").is_some() && window.query_by_label("Non").is_some());
    click(&mut window, "Non");
    terminal.write(b"\r".to_vec()); // the fake takes its keys by lines
    wait_until(&mut window, "the choice typed", || terminal.screen_text().contains("received: 2"));
    wait_for(&mut window, "the menu gone", |w| w.query_by_label("Claude peut continuer ?").is_none());

    // The terminal is still there, behind.
    click(&mut window, "Voir le terminal");
    assert!(window.query_by_label("Message à Claude").is_none(), "the terminal itself");
    click(&mut window, "Voir le chat");
    assert!(window.query_by_label("Message à Claude").is_some());
    world.atelier.shutdown();
}

/// A question opens over the line to write in, whole, and the conversation does not move.
#[test]
fn a_question_opens_over_the_conversation_without_moving_it() {
    let _guard = one_at_a_time();
    for layout in ["roulette", "grid"] {
        let world = World::new();
        let atelier = &world.atelier;
        for (key, value) in [("layout", layout), ("aesthetic", "on")] {
            atelier.change_setting(key, value).unwrap();
        }
        let mut window = world.window();
        let terminal = a_session(atelier, &mut window);
        let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
        let folder = atelier.paths.claude_home.join("projects").join("somewhere");
        fs::create_dir_all(&folder).unwrap();
        let said: String = (0..40).map(|n| format!("{}\n", json!({"type": "assistant", "message": {"content": [{"type": "text", "text": format!("Parole {n}.")}]}}))).collect();
        fs::write(folder.join(format!("{}.jsonl", sessions[0]["conversation"].as_str().unwrap())), said).unwrap();
        wait_for(&mut window, "the conversation", |w| w.query_by_label("Parole 39.").is_some());
        let calm = |window: &mut Harness<'_, App>| {
            wait_until(window, "it is calm", || terminal.view()["working"] != true);
            turned(window);
        };
        let places = |w: &Harness<'_, App>| (w.get_by_label("Parole 39.").rect(), w.get_by_label("Message à Claude").rect());
        calm(&mut window);
        let before = places(&window);

        let question = "Ouvre la maquette et clique sur les petites équipes pour voir l'échange. Quelle présentation veux-tu ?";
        atelier.send_text(&terminal, "show-question");
        wait_for(&mut window, "the whole question", |w| w.query_by_label(question).is_some());
        calm(&mut window);
        let after = places(&window);
        // It worked just before: the place of the line that says so is kept, no more.
        assert!((after.0.top() - before.0.top()).abs() < 30.0, "{layout}: the conversation stays: {before:?} {after:?}");
        assert!((after.1.top() - before.1.top()).abs() < 1.0, "{layout}: the line stays: {before:?} {after:?}");
        assert!(window.get_by_label("Barre compacte").rect().bottom() <= after.1.top(), "{layout}: the choices over the line");
        assert!(window.query_by_label_contains("Type something").is_none(), "the line is for that");
        assert!(window.query_by_label_contains("Recommended").is_none() && window.query_by_label("Vignettes en bas").is_some());

        // Put away to read behind, and back.
        click(&mut window, "Réduire");
        assert!(window.query_by_label("Barre compacte").is_none());
        click(&mut window, "Afficher");
        turned(&mut window);

        // An answer the question does not take comes back in the line.
        let field = window.get_by_label("Message à Claude");
        field.focus();
        field.type_text("Une fiche par équipe");
        window.key_press(egui::Key::Enter);
        frames(&mut window);
        let written = |w: &Harness<'_, App>| w.get_by_label("Message à Claude").value().unwrap_or_default();
        assert_eq!(written(&window), "");
        wait_for(&mut window, "the words back", |w| written(w) == "Une fiche par équipe");

        // A choice types its number: after the one that asked for the line of the free answer.
        click(&mut window, "Colonne à droite");
        terminal.write(b"\r".to_vec()); // the fake takes its keys by lines
        wait_until(&mut window, "the choice typed", || terminal.screen_text().contains("received: 42"));
        wait_for(&mut window, "the question gone", |w| w.query_by_label(question).is_none());
        calm(&mut window);
        assert!((places(&window).0.top() - before.0.top()).abs() < 1.0, "{layout}: nor when it goes");
        atelier.shutdown();
    }
}

/// A new folder: Claude Code asks to trust it, and the chat shows it with its buttons.
#[test]
fn the_trust_question_of_a_new_folder_is_answered_in_the_chat() {
    let _guard = one_at_a_time();
    for layout in ["roulette", "grid"] {
        let world = World::new();
        let atelier = &world.atelier;
        atelier.change_setting("aesthetic", "on").unwrap();
        atelier.change_setting("layout", layout).unwrap();
        let mut window = world.window();
        let terminal = a_session(atelier, &mut window);
        atelier.send_text(&terminal, "show-trust");
        wait_for(&mut window, "the question", |w| w.query_by_label("Tu fais confiance à ce dossier ?").is_some());
        turned(&mut window);
        assert_eq!(terminal.view()["asking"], true);
        assert!(window.query_by_label_contains("C:\\Dev\\Jeu").is_some(), "which folder");
        assert!(window.query_by_label("Oui, je fais confiance à ce dossier").is_some());
        assert!(window.query_by_label("Annuler").is_none(), "Escape would close the session");
        assert!(window.query_by_label("Répondre dans le terminal").is_none());

        // What is written meanwhile waits in the line: sent now, it would answer for the player.
        let field = window.get_by_label("Message à Claude");
        field.focus();
        field.type_text("Bonjour");
        window.key_press(egui::Key::Enter);
        frames(&mut window);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(window.get_by_label("Message à Claude").value().unwrap_or_default().trim(), "Bonjour", "{layout}");
        assert!(terminal.screen_text().contains("Trust this folder?"), "{layout}: nothing was sent");

        click(&mut window, "Non, fermer la session");
        wait_for(&mut window, "answered", |w| w.query_by_label("Tu fais confiance à ce dossier ?").is_none());
        atelier.shutdown();
    }
}

/// A command the super agents keep asking shows a "!" that leads to allowing it for good.
#[test]
fn a_command_asked_often_shows_a_mark_to_allow_it_for_good() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    world.atelier.change_setting("super_account", "claude").unwrap();
    let mission = world.atelier.start_mission("Go", Some("Demo"), None).unwrap();
    let task = mission["id"].as_str().unwrap();
    for n in 0..atelier::atelier::OFTEN_ASKED {
        world.atelier.ask_chief(task, &format!("cargo test case{n}"), "to check").unwrap();
        world.atelier.ask_chief(task, &format!("cargo build -p x{n}"), "to build").unwrap();
    }
    wait_for(&mut window, "the mark", |w| w.query_by_label_contains("2 commande(s) souvent demandée(s)").is_some());
    window.get_by_label_contains("commande(s) souvent demandée(s)").click();
    frames(&mut window);
    assert!(window.query_by_label("Commandes souvent demandées").is_some());
    assert!(window.query_by_label("cargo test").is_some() && window.query_by_label("cargo build").is_some());
    assert_eq!(window.query_all_by_label_contains("Demo · demandée 10 fois").count(), 2);
    assert!(window.query_by_label_contains("Dernière : cargo test case9").is_some(), "an example, to read");

    click(&mut window, "Toujours autoriser : cargo test");
    assert_eq!(world.atelier.always_allowed("Demo"), vec!["cargo test"]);
    assert!(window.query_by_label("Toujours autoriser : cargo test").is_none(), "gone from the list");
    click(&mut window, "Ne plus proposer : cargo build");
    assert!(window.query_by_label("Plus rien à voir ici.").is_some());
    assert_eq!(world.atelier.always_allowed("Demo"), vec!["cargo test"], "set aside, not allowed");
    click(&mut window, "Fermer");
    wait_for(&mut window, "the mark to go away", |w| w.query_by_label_contains("souvent demandée").is_none());
}

/// A pasted text shows as one line saying how long it is, without its tags; a
/// long message is cut short; both unfold on demand.
#[test]
fn the_chat_folds_pasted_texts_and_long_messages() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.change_setting("aesthetic", "on").unwrap();
    let mut window = world.window();
    let terminal = world.atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || terminal.prompt_box().is_some());
    window.state_mut().show_terminal(&terminal.id);
    frames(&mut window);
    let sessions: Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let id = sessions[0]["conversation"].as_str().unwrap().to_owned();
    let folder = world.atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let user = |content: &str| format!("{}\n", json!({"type": "user", "message": {"role": "user", "content": content}}));
    let long: String = (1..=20).map(|n| format!("ligne numéro {n}\n")).collect();
    let text = user("Regarde ce journal :\n<pasted_content id=\"98db\">\nerreur un\nerreur deux\nerreur trois\n</pasted_content id=\"98db\">") + &user(&long);
    fs::write(folder.join(format!("{id}.jsonl")), text).unwrap();
    wait_for(&mut window, "the conversation", |w| w.query_by_label("Regarde ce journal :").is_some());
    assert!(window.query_by_label("Texte collé · 3 lignes").is_some());
    assert!(window.query_by_label_contains("pasted_content").is_none(), "no tags");
    assert!(window.query_by_label_contains("erreur deux").is_none(), "folded");
    assert!(window.query_by_label_contains("ligne numéro 8").is_some() && window.query_by_label_contains("ligne numéro 9").is_none(), "cut short");

    window.query_all_by_label("Voir tout").next().unwrap().click();
    frames(&mut window);
    assert!(window.query_by_label_contains("erreur deux").is_some(), "unfolded");
    click(&mut window, "Réduire");
    assert!(window.query_by_label_contains("erreur deux").is_none(), "folded again");
    window.query_all_by_label("Voir tout").nth(1).unwrap().click();
    frames(&mut window);
    assert!(window.query_by_label_contains("ligne numéro 20").is_some(), "all of it");
}

/// Shown as a chat, a session gets its + and microphone beside the line to write
/// in, and what is dictated goes into that line, not the terminal behind.
#[test]
fn dictating_in_the_chat_writes_in_its_line() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.change_setting("aesthetic", "on").unwrap();
    fake_whisper(&world, "dicte quarante-deux\n");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    let terminal = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || terminal.prompt_box().is_some());
    window.state_mut().show_terminal(&terminal.id);
    frames(&mut window);
    let micro = window.get_by_label("Micro").rect();
    let line = window.get_by_label("Message à Claude").rect();
    assert!(micro.min.y >= line.min.y - 4.0 && micro.max.x > line.max.x, "beside the line, on its right: {micro:?} {line:?}");
    assert_eq!(window.get_all_by_label("Micro").count(), 1, "not in the top bar as well");

    let message = window.get_by_label("Message à Claude");
    message.focus();
    message.type_text("Regarde :");
    frames(&mut window);
    click(&mut window, "Micro");
    assert_eq!(atelier.dictation_stage(&terminal.id), Some("listening"));
    assert!(window.query_by_label("Dictée en cours").is_some(), "the voice shows above the line");
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage(&terminal.id).is_none());
    wait_for(&mut window, "the words in the line", |w| w.get_by_label("Message à Claude").value().as_deref() == Some("Regarde : dicte quarante-deux"));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!terminal.screen_text().contains("dicte"), "nothing in the terminal behind");

    // Sent from there, like anything typed.
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    wait_until(&mut window, "the message in the session", || terminal.screen_text().contains("dicte quarante-deux"));
    atelier.shutdown();
}

/// In the aesthetic mode an Antigravity session is a chat too, read from the
/// conversation its history names for its folder.
#[test]
fn the_aesthetic_mode_shows_an_antigravity_session_as_a_chat() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.change_setting("aesthetic", "on").unwrap();
    let mut stored = world.atelier.config();
    stored["antigravity"] = json!(fake_cli().to_string_lossy());
    config::write(&world.atelier.paths.data.join("config.json"), &stored).unwrap();
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    let terminal = atelier.open_free_session("antigravity").unwrap();
    window.state_mut().show_terminal(&terminal.id);
    frames(&mut window);
    wait_for(&mut window, "the empty chat", |w| w.query_by_label_contains("La conversation apparaîtra ici").is_some());
    assert!(window.query_by_label("Message à Antigravity").is_some());

    // The player chooses which programs: Claude alone leaves Antigravity in its terminal.
    assert!(atelier.change_setting("aesthetic_for", "nobody").is_err());
    atelier.change_setting("aesthetic_for", "claude").unwrap();
    wait_for(&mut window, "its terminal", |w| w.query_by_label("Message à Antigravity").is_none());
    click(&mut window, ACTIONS);
    assert!(window.query_by_label("Fermer").is_some() && window.query_by_label("Voir le chat").is_none() && window.query_by_label("Voir le terminal").is_none(), "no switch either");
    atelier.change_setting("aesthetic_for", "antigravity").unwrap();
    wait_for(&mut window, "the chat again", |w| w.query_by_label("Message à Antigravity").is_some());

    let gemini = atelier.paths.gemini_home.join("antigravity-cli");
    let logs = gemini.join("brain").join("c0nv").join(".system_generated").join("logs");
    fs::create_dir_all(&logs).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    fs::write(gemini.join("history.jsonl"), format!("{}\n", json!({"display": "x", "timestamp": now, "workspace": terminal.spec.folder.to_string_lossy(), "conversationId": "c0nv"}))).unwrap();
    let step = |value: Value| format!("{value}\n");
    let text = step(json!({"step_index": 0, "type": "USER_INPUT", "content": "<USER_REQUEST>\nAjoute un bouton.\n</USER_REQUEST>"}))
        + &step(json!({"step_index": 1, "type": "PLANNER_RESPONSE", "content": "Je regarde **la boutique**.", "tool_calls": [{"name": "run_command", "args": {"CommandLine": "\"git status\""}}]}))
        + &step(json!({"step_index": 2, "type": "GENERIC", "status": "DONE", "content": "Created At: x\nCompleted At: y\nOn branch main"}));
    fs::write(logs.join("transcript.jsonl"), text).unwrap();
    wait_for(&mut window, "the conversation", |w| w.query_by_label("Ajoute un bouton.").is_some());
    assert!(window.query_by_label_contains("la boutique").is_some());
    assert!(window.query_by_label("Outil : A lancé : git status").is_some());
    // A question of its own, not drawn as buttons: answered in the terminal.
    assert!(window.query_by_label("Répondre dans le terminal").is_none());
    atelier.send_text(&terminal, "Do you trust this folder?");
    wait_for(&mut window, "the question", |w| w.query_by_label("Répondre dans le terminal").is_some());
    click(&mut window, "Répondre dans le terminal");
    assert!(window.query_by_label("Message à Antigravity").is_none(), "its terminal");
    click(&mut window, ACTIONS);
    assert!(window.query_by_label("Voir le chat").is_some(), "and back on demand");
    atelier.shutdown();
}

/// In the settings, once the aesthetic mode is on: for both programs, or one.
#[test]
fn the_aesthetic_mode_is_chosen_for_claude_antigravity_or_both() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    settings(&mut window, "Apparence");
    let chooser = |w: &Harness<'_, App>| w.query_by_label("Pour : Les deux").is_some();
    assert!(!chooser(&window), "nothing to choose while it is off");
    click(&mut window, "Mode esthétique");
    wait_for(&mut window, "both by default", |w| chooser(w));
    click(&mut window, "Pour : Antigravity");
    assert_eq!(world.atelier.config()["settings"]["aesthetic_for"], "antigravity");
}

/// The session in the middle of the roulette.
fn in_the_middle(window: &Harness<'_, App>) -> String {
    match &window.state().pane_places()[..] {
        [(atelier::ui::Pane::Terminal(id), _)] => id.clone(),
        other => panic!("one session in the middle: {other:?}"),
    }
}

/// Until the roulette has stopped sliding.
fn turned(window: &mut Harness<'_, App>) {
    for _ in 0..60 {
        window.step();
    }
}

#[test]
fn the_roulette_shows_one_session_and_turns_to_the_others() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    assert!(atelier.change_setting("layout", "pile").is_err());
    atelier.change_setting("layout", "roulette").unwrap();
    let mut window = world.window();
    frames(&mut window);
    let first = atelier.open_free_session("shell").unwrap();
    frames(&mut window);
    assert_eq!(in_the_middle(&window), first.id);
    assert!(window.query_by_label("Session suivante").is_none(), "alone, nowhere to turn");

    let others: Vec<_> = (0..3).map(|_| atelier.open_free_session("shell").unwrap()).collect();
    let all: Vec<String> = std::iter::once(&first).chain(&others).map(|t| t.id.clone()).collect();
    turned(&mut window);
    assert_eq!(in_the_middle(&window), first.id, "what opens behind does not take the middle");
    let place = window.state().pane_places()[0].1;
    assert_eq!(window.query_all_by_label_contains("Aller à ").count(), 4, "a medallion each");
    assert_eq!(window.query_all_by_label_contains("Voir ").count(), 3, "the others behind");

    // The arrows, the keys, all the way round.
    click(&mut window, "Session suivante");
    assert_eq!(in_the_middle(&window), all[1]);
    turned(&mut window);
    assert_eq!(window.state().pane_places()[0].1, place, "each takes the same place");
    click(&mut window, "Session précédente");
    click(&mut window, "Session précédente");
    assert_eq!(in_the_middle(&window), all[3], "before the first, the last");
    window.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Tab);
    frames(&mut window);
    assert_eq!(in_the_middle(&window), all[0]);
    window.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Tab);
    frames(&mut window);
    assert_eq!(in_the_middle(&window), all[3]);
    turned(&mut window);

    // Only the middle one hears the keyboard.
    window.event(egui::Event::Text("echo au-milieu".to_owned()));
    frames(&mut window);
    wait_until(&mut window, "the words", || others[2].screen_text().contains("au-milieu"));
    assert!(!first.screen_text().contains("au-milieu") && !others[0].screen_text().contains("au-milieu"));

    // A card behind comes to the front, by the part of it that shows.
    let beside = egui::pos2(place.right() + 30.0, place.center().y - 60.0);
    tap(&mut window, beside);
    assert_eq!(in_the_middle(&window), all[0], "the next one, on the right");

    // The middle one closed, the next takes its place.
    atelier.close_terminal(&all[0]);
    turned(&mut window);
    assert_eq!(in_the_middle(&window), all[1]);

    // From the list on the left too; and side by side again on demand.
    window.state_mut().show_terminal(&all[3]);
    turned(&mut window);
    assert_eq!(in_the_middle(&window), all[3]);
    click(&mut window, "Affichage : Grille");
    assert_eq!(atelier.config()["settings"]["layout"], "grid", "kept for the next start");
    assert_eq!(window.state().pane_places().len(), 3);
    assert!(window.query_by_label("Session suivante").is_none());
    click(&mut window, "Affichage : Roulette");
    assert_eq!(in_the_middle(&window), all[3], "where it was");
    atelier.shutdown();
}

/// The bar under the roulette writes to the chief, even with an agent in the
/// middle, unless the player chooses to write to that agent.
#[test]
fn the_roulettes_bar_writes_to_the_chief_or_to_the_agent() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on"), ("super_account", "claude")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    frames(&mut window);
    let chief = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || chief.prompt_box().is_some());
    let mission = atelier.start_mission("Go", Some("Demo"), None).unwrap();
    let agent = atelier.terminals().into_iter().find(|t| t.id != chief.id).unwrap();
    assert_eq!(mission["terminal"], agent.id.as_str());
    wait_until(&mut window, "the agent's input line", || agent.prompt_box().is_some());
    wait_for(&mut window, "its medallion", |w| w.query_all_by_label_contains("Aller à ").count() == 2);
    let aim = |w: &Harness<'_, App>, chief: bool| w.query_by_label_contains("Destinataire : ").is_some() && w.query_by_label_contains("(chef)").is_some() == chief;

    window.state_mut().show_terminal(&agent.id);
    turned(&mut window);
    assert_eq!(in_the_middle(&window), agent.id);
    assert_eq!(window.query_all_by_label("Message à Claude").count(), 1, "one bar, not a line in the card as well");
    wait_for(&mut window, "the bar, to the agent itself", |w| w.query_by_role_and_label(Role::Button, "Destinataire : Go").is_some());
    let field = window.get_by_label("Message à Claude");
    field.focus();
    field.type_text("pour-lui");
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    wait_until(&mut window, "the agent has it", || agent.screen_text().contains("pour-lui"));
    turned(&mut window);
    assert_eq!(in_the_middle(&window), agent.id, "still there");

    // Its chief, when chosen: what was being written goes along.
    let field = window.get_by_label("Message à Claude");
    field.focus();
    field.type_text("pour-le-chef");
    frames(&mut window);
    window.get_by_label_contains("Destinataire : ").click();
    turned(&mut window);
    assert!(aim(&window, true));
    assert_eq!(window.get_by_label("Message à Claude").value().as_deref(), Some("pour-le-chef"));
    window.get_by_label("Message à Claude").focus();
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    wait_until(&mut window, "the chief has it", || chief.screen_text().contains("pour-le-chef"));
    assert!(!chief.screen_text().contains("pour-lui") && !agent.screen_text().contains("pour-le-chef"), "each its own");
    turned(&mut window);
    assert_eq!(in_the_middle(&window), chief.id, "to see the answer come");

    // Back on the agent, the bar goes to the agent again.
    window.state_mut().show_terminal(&agent.id);
    turned(&mut window);
    assert!(aim(&window, false));
    atelier.shutdown();
}

/// What Claude Code predicts shows in the empty line of a chat, in the grid and in the
/// roulette's bar. Tab or the right arrow writes it there; nothing goes before Enter.
#[test]
fn what_claude_predicts_is_completed_in_the_line() {
    let _guard = one_at_a_time();
    for layout in ["grid", "roulette"] {
        let world = World::new();
        let atelier = &world.atelier;
        for (key, value) in [("layout", layout), ("aesthetic", "on")] {
            atelier.change_setting(key, value).unwrap();
        }
        let mut window = world.window();
        frames(&mut window);
        let terminal = atelier.open_free_session("claude").unwrap();
        wait_until(&mut window, "its input line", || terminal.prompt_box().is_some());
        window.state_mut().show_terminal(&terminal.id);
        turned(&mut window);
        let line = |w: &Harness<'_, App>| w.get_by_label("Message à Claude").value().unwrap_or_default();
        for key in [egui::Key::Tab, egui::Key::ArrowRight] {
            atelier.send_text(&terminal, "suggest:lance les tests");
            wait_until(&mut window, "the prediction", || terminal.suggestion().as_deref() == Some("lance les tests"));
            window.get_by_label("Message à Claude").focus();
            frames(&mut window);
            assert_eq!(line(&window), "", "only shown");
            window.key_press(key);
            frames(&mut window);
            assert_eq!(line(&window), "lance les tests", "{layout} {key:?}");
            assert!(!terminal.screen_text().contains("received: lance"), "not sent yet");
            // Still in the line, after it.
            window.get_by_label("Message à Claude").type_text(" vite");
            window.key_press(egui::Key::Enter);
            wait_until(&mut window, "sent", || terminal.screen_text().contains("received: lance les tests vite"));
            frames(&mut window);
            assert_eq!(line(&window), "");
        }
        // Something else written: the prediction is left alone.
        atelier.send_text(&terminal, "suggest:lance les tests");
        wait_until(&mut window, "the prediction", || terminal.suggestion().is_some());
        let field = window.get_by_label("Message à Claude");
        field.focus();
        field.type_text("non");
        frames(&mut window);
        window.key_press(egui::Key::ArrowRight);
        frames(&mut window);
        assert_eq!(line(&window), "non");
        atelier.shutdown();
    }
}

/// What is dictated in the roulette's bar goes into its line, for the agent
/// in the middle.
#[test]
fn dictating_in_the_roulettes_bar_writes_in_its_line() {
    let _guard = one_at_a_time();
    let world = World::new();
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on"), ("super_account", "claude")] {
        world.atelier.change_setting(key, value).unwrap();
    }
    fake_whisper(&world, "dicte quarante-deux\n");
    let (atelier, mut window) = dictating_window(&world, listen_until_stopped());
    let chief = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || chief.prompt_box().is_some());
    let mission = atelier.start_mission("Go", Some("Demo"), None).unwrap();
    let agent = mission["terminal"].as_str().unwrap().to_owned();
    window.state_mut().show_terminal(&agent);
    turned(&mut window);
    wait_for(&mut window, "the bar, to the agent", |w| w.query_by_label_contains("Destinataire : ").is_some() && w.query_by_label_contains("(chef)").is_none());
    assert_eq!(in_the_middle(&window), agent);
    assert_eq!(window.get_all_by_label("Micro").count(), 1, "in the bar, not in the card as well");
    click(&mut window, "Micro");
    assert_eq!(atelier.dictation_stage(&agent), Some("listening"));
    click(&mut window, "Terminer la dictée");
    wait_until(&mut window, "the end", || atelier.dictation_stage(&agent).is_none());
    wait_for(&mut window, "the words in the bar", |w| w.get_by_label("Message à Claude").value().as_deref() == Some("dicte quarante-deux"));
    assert_eq!(in_the_middle(&window), agent, "nothing is sent yet");
    let written = atelier.terminals().into_iter().find(|t| t.id == agent).unwrap();
    assert!(!written.screen_text().contains("dicte"));
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    wait_until(&mut window, "the agent has it", || written.screen_text().contains("dicte quarante-deux"));
    assert!(!chief.screen_text().contains("dicte"), "not its chief");
    atelier.shutdown();
}

/// In the aesthetic mode a pasted picture shows above the line, can be taken off,
/// goes with the message, and shows in the conversation; as a grid or a roulette.
#[test]
fn a_picture_pasted_in_a_chat_shows_before_and_after_it_is_sent() {
    use atelier::view::{Copied, ask_paste};
    let _guard = one_at_a_time();
    for layout in ["grid", "roulette"] {
        let world = World::new();
        world.atelier.change_setting("aesthetic", "on").unwrap();
        world.atelier.change_setting("layout", layout).unwrap();
        let picture = atelier::view::png_from_rgba(40, 20, &[90; 40 * 20 * 4]);
        let copied = Arc::new(Mutex::new(Copied { text: false, image: Some(picture.clone()) }));
        let (atelier, mut window) = copying_window(&world, copied.clone());
        let folder = world.top.join("home").join("images").join("sessions");
        let terminal = atelier.open_free_session("claude").unwrap();
        wait_until(&mut window, "its input line", || terminal.prompt_box().is_some());
        window.state_mut().show_terminal(&terminal.id);
        frames(&mut window);

        ask_paste();
        frames(&mut window);
        assert!(window.query_by_label("Image 1 à envoyer").is_some(), "{layout}: it shows");
        let (shot, line) = (window.get_by_label("Image 1 à envoyer").rect(), window.get_by_label("Message à Claude").rect());
        assert!(shot.bottom() <= line.top() + 1.0, "{layout}: above the line: {shot:?} {line:?}");
        assert!(!folder.exists(), "{layout}: nothing typed in the terminal behind");
        click(&mut window, "+");
        click(&mut window, "Coller une image");
        assert!(window.query_by_label("Image 2 à envoyer").is_some());
        click(&mut window, "Retirer l'image 1");
        assert!(window.query_by_label("Image 1 à envoyer").is_some() && window.query_by_label("Image 2 à envoyer").is_none(), "{layout}: one left");

        // Not a picture after all: said, and nothing added.
        copied.lock().unwrap().image = Some(b"\x89PNG\r\n\x1a\nrest".to_vec());
        ask_paste();
        frames(&mut window);
        assert!(window.query_by_label("Image 2 à envoyer").is_none());

        // The line has the keyboard, to add words; Enter sends both.
        window.get_by_label("Message à Claude").type_text("que vois-tu");
        frames(&mut window);
        window.key_press(egui::Key::Enter);
        frames(&mut window);
        assert!(window.query_by_label("Image 1 à envoyer").is_none(), "{layout}: gone from the line");
        assert_eq!(fs::read(folder.join("screen-1.png")).unwrap(), picture);
        let received = || terminal.screen_text().replace('\n', "");
        wait_until(&mut window, "picture and words, in one message", || {
            let screen = received();
            screen.find("received:").is_some_and(|at| screen[at..].contains("screen-1.png") && screen[at..].contains("que vois-tu"))
        });

        // A picture alone is a message too.
        copied.lock().unwrap().image = Some(picture.clone());
        ask_paste();
        wait_for(&mut window, "the way clear", |w| w.query_by_label("Envoi de l'image…").is_none());
        click(&mut window, "Envoyer à Claude");
        wait_until(&mut window, "the second message", || { let s = received(); s.find("received:").is_some_and(|at| s[at..].contains("screen-2.png")) });

        // Claude Code's file has it: it shows in the conversation.
        let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
        let place = atelier.paths.claude_home.join("projects").join("somewhere");
        fs::create_dir_all(&place).unwrap();
        // The same 1x1 picture, as Claude Code keeps it.
        let data = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let line = json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "[Image #1] que vois-tu"},
                          {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}}]}});
        fs::write(place.join(format!("{}.jsonl", sessions[0]["conversation"].as_str().unwrap())), format!("{line}\n")).unwrap();
        wait_for(&mut window, "the picture in the conversation", |w| w.query_by_label("Image envoyée").is_some());
        assert!(window.query_by_label("que vois-tu").is_some(), "{layout}: its words, without the mark");

        // Behind the chat, the terminal takes a picture as before.
        click(&mut window, "Voir le terminal");
        window.state_mut().show_terminal(&terminal.id);
        frames(&mut window);
        ask_paste();
        frames(&mut window);
        assert!(folder.join("screen-3.png").exists(), "{layout}");
        atelier.shutdown();
    }
}

/// A picture pasted with an agent in the middle goes to the chief's bar, and along when the player turns to the agent.
#[test]
fn a_picture_in_the_roulettes_bar_goes_where_the_message_goes() {
    use atelier::view::{Copied, ask_paste};
    let _guard = one_at_a_time();
    let world = World::new();
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on"), ("super_account", "claude")] {
        world.atelier.change_setting(key, value).unwrap();
    }
    let picture = atelier::view::png_from_rgba(2, 2, &[7; 16]);
    let (atelier, mut window) = copying_window(&world, Arc::new(Mutex::new(Copied { text: false, image: Some(picture) })));
    let chief = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || chief.prompt_box().is_some());
    let mission = atelier.start_mission("Go", Some("Demo"), None).unwrap();
    let agent = atelier.terminals().into_iter().find(|t| mission["terminal"] == t.id.as_str()).unwrap();
    window.state_mut().show_terminal(&agent.id);
    turned(&mut window);
    wait_for(&mut window, "the bar, to the agent", |w| w.query_by_role_and_label(Role::Button, "Destinataire : Go").is_some());
    ask_paste();
    frames(&mut window);
    assert!(window.query_by_label("Image 1 à envoyer").is_some());
    window.get_by_label_contains("Destinataire : ").click();
    turned(&mut window);
    assert!(window.query_by_label_contains("(chef)").is_some());
    assert!(window.query_by_label("Image 1 à envoyer").is_some(), "along with the words");
    window.get_by_label_contains("Destinataire : ").click();
    turned(&mut window);
    assert!(window.query_by_label_contains("(chef)").is_none() && window.query_by_label("Image 1 à envoyer").is_some(), "and back");
    click(&mut window, "Envoyer à Claude");
    wait_until(&mut window, "the agent has it", || agent.screen_text().replace('\n', "").contains("screen-1.png"));
    assert!(!chief.screen_text().replace('\n', "").contains("screen-1.png"));
    atelier.shutdown();
}

/// As a roulette, a second session can be kept beside the one in the middle,
/// while the others still turn.
#[test]
fn two_sessions_stay_side_by_side_in_the_roulette() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    atelier.change_setting("layout", "roulette").unwrap();
    let mut window = world.window();
    frames(&mut window);
    let all: Vec<_> = (0..4).map(|_| atelier.open_free_session("shell").unwrap()).collect();
    let id = |at: usize| all[at].id.clone();
    let names = |w: &Harness<'_, App>| w.state().pane_places().into_iter().map(|(pane, _)| match pane {
        atelier::ui::Pane::Terminal(id) => id,
        other => format!("{other:?}"),
    }).collect::<Vec<_>>();
    turned(&mut window);
    assert_eq!(names(&window), [id(0)]);

    // Chosen from the button of the middle card.
    let beside = |window: &mut Harness<'_, App>, at: usize| {
        click(window, "Côte à côte");
        let list: Vec<String> = all.iter().map(|t| format!("Mettre à côté : {}", t.spec.title)).collect();
        click(window, &list[at]);
        turned(window);
    };
    beside(&mut window, 2);
    assert_eq!(names(&window), [id(0), id(2)]);
    let places = |w: &Harness<'_, App>| { let p = w.state().pane_places(); (p[0].1, p[1].1) };
    let (first, second) = places(&window);
    assert!(first.right() < second.left() && (first.width() - second.width()).abs() < 1.0, "half each: {first:?} {second:?}");
    assert_eq!(window.query_all_by_label_contains("Aller à ").count(), 3, "the one beside is out of the row");

    // The others turn; the one beside stays, and both are real.
    click(&mut window, "Session suivante");
    turned(&mut window);
    assert_eq!(names(&window), [id(1), id(2)]);
    click(&mut window, "Session suivante");
    turned(&mut window);
    assert_eq!(names(&window), [id(3), id(2)], "past the one beside");
    for (place, at, said) in [(second, 2, "echo a-droite"), (first, 3, "echo a-gauche")] {
        tap(&mut window, place.center());
        window.event(egui::Event::Text(said.to_owned()));
        frames(&mut window);
        wait_until(&mut window, said, || all[at].screen_text().contains(&said[5..]));
    }
    assert!(!all[2].screen_text().contains("a-gauche") && !all[3].screen_text().contains("a-droite"));

    // The edge between them moves, and never hides one.
    let gap = egui::pos2((first.right() + second.left()) / 2.0, first.center().y);
    drag_holding(&mut window, gap, gap + egui::vec2(120.0, 0.0), egui::Modifiers::NONE);
    let (wider, narrower) = places(&window);
    assert!((wider.width() - first.width() - 120.0).abs() < 2.0 && narrower.width() < second.width(), "{wider:?} {narrower:?}");
    let gap = egui::pos2((wider.right() + narrower.left()) / 2.0, first.center().y);
    drag_holding(&mut window, gap, gap + egui::vec2(2000.0, 0.0), egui::Modifiers::NONE);
    assert!(places(&window).1.width() > 300.0);

    // Swapped, shown from the list, replaced.
    click(&mut window, "Côte à côte");
    click(&mut window, "Échanger les deux places");
    turned(&mut window);
    assert_eq!(names(&window), [id(2), id(3)]);
    window.state_mut().show_terminal(&id(3));
    turned(&mut window);
    assert_eq!(names(&window), [id(2), id(3)], "already there: nothing turns");
    beside(&mut window, 0);
    assert_eq!(names(&window), [id(2), id(0)]);

    // Closed, the other is alone again; taken off, it goes back to the row.
    atelier.close_terminal(&id(0));
    turned(&mut window);
    assert_eq!(names(&window), [id(2)]);
    beside(&mut window, 1);
    click(&mut window, "Ne plus mettre à côté");
    turned(&mut window);
    assert_eq!(names(&window), [id(2)]);
    assert!(all[1].alive(), "nothing is closed");
    beside(&mut window, 1);
    atelier.close_terminal(&id(2));
    atelier.close_terminal(&id(3));
    turned(&mut window);
    assert_eq!(names(&window), [id(1)], "the last one takes the middle");
    assert!(window.query_by_label("Côte à côte").is_none(), "alone, nothing to put beside");
    atelier.shutdown();
}

/// A message not sent yet is there after the window was closed; the arrows bring back those sent before.
#[test]
fn the_line_keeps_what_is_written_and_recalls_what_was_sent() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let first = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || first.prompt_box().is_some());
    turned(&mut window);
    let line = |window: &Harness<'_, App>| window.get_by_label("Message à Claude").value().unwrap_or_default();
    window.get_by_label("Message à Claude").focus();
    window.get_by_label("Message à Claude").type_text("pas encore envoyé");
    frames(&mut window);
    let drafts = atelier.paths.data.join("drafts.json");
    wait_until(&mut window, "it to be kept", || fs::read_to_string(&drafts).unwrap_or_default().contains("pas encore envoyé"));

    // Closed, then the session opened again in another window.
    drop(window);
    let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let (entry, conversation) = (sessions[0]["id"].as_str().unwrap().to_owned(), sessions[0]["conversation"].as_str().unwrap().to_owned());
    atelier.close_terminal(&first.id);
    let mut window = world.window();
    let again = atelier.resume_free_session(&entry).unwrap();
    wait_until(&mut window, "its input line", || again.prompt_box().is_some());
    turned(&mut window);
    assert_eq!(line(&window), "pas encore envoyé");

    // What was sent before, read from its conversation; what the Ai-telier wrote is not the player's.
    let folder = atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let said: String = ["le premier", "[Ai-telier] Message du sub agent", "le deuxième", "le deuxième"].iter()
        .map(|text| format!("{}\n", json!({"type": "user", "message": {"content": text}}))).collect();
    fs::write(folder.join(format!("{conversation}.jsonl")), said).unwrap();
    wait_for(&mut window, "the conversation", |w| w.query_by_label("le premier").is_some());
    let press = |window: &mut Harness<'_, App>, key: egui::Key| { window.key_press(key); frames(window); };
    window.get_by_label("Message à Claude").focus();
    frames(&mut window);
    press(&mut window, egui::Key::ArrowUp);
    assert_eq!(line(&window), "pas encore envoyé", "what is being written is never replaced");
    press(&mut window, egui::Key::Enter);
    wait_until(&mut window, "it to be sent", || again.screen_text().contains("pas encore envoy"));
    assert_eq!(line(&window), "");
    wait_until(&mut window, "nothing left to keep", || !fs::read_to_string(&drafts).unwrap_or_default().contains("pas encore"));
    for (key, expected) in [(egui::Key::ArrowUp, "le deuxième"), (egui::Key::ArrowUp, "le premier"), (egui::Key::ArrowUp, "le premier"),
                            (egui::Key::ArrowDown, "le deuxième"), (egui::Key::ArrowDown, "")] {
        press(&mut window, key);
        assert_eq!(line(&window), expected, "after {key:?}");
    }
    // One brought back then changed is the player's own again.
    press(&mut window, egui::Key::ArrowUp);
    window.get_by_label("Message à Claude").type_text(" bis");
    frames(&mut window);
    press(&mut window, egui::Key::ArrowUp);
    assert_eq!(line(&window), "le deuxième bis");
    // Two lines kept as they are, for another session too: each its own.
    let other = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || other.prompt_box().is_some());
    window.state_mut().show_terminal(&other.id);
    turned(&mut window);
    assert!(window.query_by_label(&format!("Destinataire : {}", other.spec.title)).is_some(), "the other is in the middle");
    assert_eq!(line(&window), "", "another session has its own line");
    window.state_mut().show_terminal(&again.id);
    turned(&mut window);
    assert_eq!(line(&window), "le deuxième bis", "and the first still has its own");
    atelier.shutdown();
}

/// With nothing open, the last discussions can be taken up again, each with the folder it works on.
#[test]
fn the_empty_page_offers_the_last_discussions_with_their_folder() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    let start = |title: &str| {
        let task = atelier.start_task(title, Some("Demo"), Vec::new(), Some("claude")).unwrap();
        atelier.close_terminal(task["terminal"].as_str().unwrap());
        std::thread::sleep(Duration::from_millis(30));
        task["id"].as_str().unwrap().to_owned()
    };
    let (_oldest, gate, filed) = (start("Oldest"), start("Fix the gate"), start("Filed away"));
    atelier.finish_task(&filed, true).unwrap();
    let free = atelier.open_free_session("claude").unwrap();
    atelier.close_terminal(&free.id);
    std::thread::sleep(Duration::from_millis(30));
    let late = start("Last one");
    let mut window = world.window();
    frames(&mut window);
    let path = world.repo.to_string_lossy().replace('/', "\\");
    let top = |window: &Harness<'_, App>, words: &str| window.get_by_label_contains(&format!("Reprendre : {words}")).rect().top();
    assert!(window.query_by_label(&format!("Reprendre : Fix the gate, dans Demo  ·  {path}")).is_some(), "the project and where it is");
    assert!(window.query_by_label("Reprendre : Session libre 1, dans Tous les projets").is_some());
    assert!(top(&window, "Last one") < top(&window, "Session libre 1") && top(&window, "Session libre 1") < top(&window, "Fix the gate"), "the last used first");
    assert!(window.query_by_label_contains("Reprendre : Oldest").is_none(), "three at most");
    assert!(window.query_by_label_contains("Reprendre : Filed away").is_none());
    assert!(window.query_by_label("Commencer : Nouvelle tâche").is_some(), "the ways to start stay");
    // Taken up again, then closed: the last used now.
    window.get_by_label_contains("Reprendre : Fix the gate").click();
    frames(&mut window);
    assert_eq!(atelier.task_view(&gate).unwrap()["running"], true);
    assert_eq!(atelier.task_view(&late).unwrap()["running"], false);
    let running = atelier.task_view(&gate).unwrap()["terminal"].as_str().unwrap().to_owned();
    atelier.close_terminal(&running);
    wait_for(&mut window, "the empty page", |w| w.query_by_label_contains("Reprendre : Fix the gate").is_some());
    wait_for(&mut window, "the new order", |w| top(w, "Fix the gate") < top(w, "Last one"));
    atelier.shutdown();
}

/// A session's edge says it works, waits or has just finished; new messages slide in, not those read at first.
#[test]
fn edges_and_messages_move_only_for_news() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = Harness::builder().with_size(egui::vec2(1400.0, 1100.0)).with_step_dt(1.0 / 60.0).build_ui_state(
        |ui, app: &mut App| { app.tick(ui.ctx()); app.draw(ui); }, App::new(atelier.clone(), None));
    let terminal = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || terminal.prompt_box().is_some());
    let life = |window: &Harness<'_, App>| window.state().liveliness(&terminal.id).0;
    let now = atelier::system::now;
    let acts = |last: f64| *terminal.activity.lock().unwrap() = atelier::terminal::Activity { last_output: now() - last, seen: now() - 60.0, burst: Some(now() - 50.0), ..Default::default() };
    acts(0.0);
    window.step();
    assert_eq!(life(&window), "Working");
    acts(10.0);
    window.step();
    assert!(life(&window).starts_with("Done"), "{}", life(&window));
    for _ in 0..110 { window.step(); }
    assert_eq!(life(&window), "Calm", "one flash, then nothing");
    // Behind another window the flash waits, lit, and goes out on the way back.
    let front = |window: &mut Harness<'_, App>, front| window.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().focused = Some(front);
    front(&mut window, false);
    acts(0.0);
    window.step();
    acts(10.0);
    window.step();
    let held = life(&window);
    assert!(held.starts_with("Done"), "{held}");
    for _ in 0..200 { window.step(); }
    assert_eq!(life(&window), held, "nothing moves");
    front(&mut window, true);
    for _ in 0..110 { window.step(); }
    assert_eq!(life(&window), "Calm");
    atelier.send_text(&terminal, "show-menu");
    wait_until(&mut window, "the question", || terminal.screen_text().contains("Do you want to proceed?"));
    window.step();
    assert_eq!(life(&window), "Asking");

    let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let folder = atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{}.jsonl", sessions[0]["conversation"].as_str().unwrap()));
    let said = |text: &str| format!("{}\n", json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}));
    let mut text = said("première") + &said("deuxième");
    fs::write(&file, &text).unwrap();
    let came = |window: &mut Harness<'_, App>, text: &str, words: &str| {
        fs::write(&file, text).unwrap();
        for _ in 0..600 {
            window.step();
            if window.query_by_label(words).is_some() {
                return window.state().liveliness(&terminal.id).1;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{words} never came");
    };
    assert_eq!(came(&mut window, &text, "deuxième"), 0, "what was there is just shown");
    text += &said("troisième");
    assert_eq!(came(&mut window, &text, "troisième"), 1);
    for _ in 0..40 { window.step(); }
    assert_eq!(window.state().liveliness(&terminal.id).1, 0, "in its place");
    // With nothing moving: no flash, no slide.
    atelier.change_setting("motion", "off").unwrap();
    for _ in 0..70 { window.step(); std::thread::sleep(Duration::from_millis(20)); }
    text += &said("quatrième");
    assert_eq!(came(&mut window, &text, "quatrième"), 0);
    atelier.shutdown();
}

/// The team view: every agent under whoever leads it; a click goes to its session.
#[test]
fn the_team_shows_who_leads_whom() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on"), ("super_account", "claude")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let chief = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || chief.prompt_box().is_some());
    wait_for(&mut window, "the choice of views", |w| w.query_by_label("Affichage : Équipe").is_some());
    click(&mut window, "Affichage : Équipe");
    assert!(window.query_by_label_contains("Chef d'orchestre : ").is_some(), "alone for now");
    let mission = atelier.start_mission("Go", Some("Demo"), None).unwrap();
    let sub = atelier.start_subagent_of(mission["id"].as_str().unwrap(), "Doors").unwrap();
    let sounds_agent = atelier.start_subagent("Sounds", Some("Demo"), None).unwrap();
    let apart = atelier.open_free_session("claude").unwrap();
    wait_for(&mut window, "its agents", |w| ["Super agent : Go", "Sub agent : Doors", "Sub agent : Sounds"].iter().all(|name| w.query_by_label(name).is_some()));
    wait_for(&mut window, "the session apart", |w| w.query_by_label_contains("À part : ").is_some());
    let place = |w: &Harness<'_, App>, name: &str| w.get_by_label_contains(name).rect();
    let (top, go, doors, sounds) = (place(&window, "Chef d'orchestre : "), place(&window, "Super agent : Go"), place(&window, "Sub agent : Doors"), place(&window, "Sub agent : Sounds"));
    assert!(top.bottom() < go.top() && go.top() == sounds.top() && go.bottom() < doors.top(), "{top:?} {go:?} {doors:?} {sounds:?}");
    assert!((doors.center().x - go.center().x).abs() < 1.0, "under its own leader");

    // The session apart starts one of its own: it has its own team, seen once it takes the other's place.
    let own = json!({"task": "Lights", "project": "Demo", "asked_by": atelier.lasting_id(&apart)});
    assert_eq!(atelier.route("POST", &["api".to_owned(), "subagents".to_owned()], own).0, 200);
    wait_until(&mut window, "its own agent", || atelier.terminals().len() == 6);
    frames(&mut window);
    assert!(window.query_by_label("Sub agent : Lights").is_none(), "one team at a time");
    let (first, second) = ("Session libre 1", "Session libre 2");
    let pill = place(&window, "À part : ").center();
    click(&mut window, &format!("À part : {second}"));
    turned(&mut window);
    turned(&mut window);
    assert!(window.query_by_label(&format!("Chef d'orchestre : {second}")).is_some() && window.query_by_label("Sub agent : Lights").is_some());
    assert!(window.query_by_label("Super agent : Go").is_none());
    assert!((place(&window, "À part : ").center() - pill).length() < 1.0, "each at the other's place");
    assert_eq!(atelier.chief().unwrap().id, chief.id, "who gets the requests does not change");
    click(&mut window, &format!("À part : {first}"));
    turned(&mut window);
    turned(&mut window);
    assert!(window.query_by_label("Sub agent : Doors").is_some() && window.query_by_label("Sub agent : Lights").is_none());

    // Two agents that finished, one already looked at: both still say so.
    let now = atelier::system::now();
    for (started, seen) in [(&sub, now), (&sounds_agent, now - 60.0)] {
        let terminal = atelier.terminals().into_iter().find(|t| t.id == started["terminal"].as_str().unwrap()).unwrap();
        *terminal.activity.lock().unwrap() = atelier::terminal::Activity { last_output: now - 10.0, seen, burst: Some(now - 50.0), worked: 40.0, ..Default::default() };
        assert_eq!(terminal.view()["waiting"], seen < now, "only the one not looked at waits for the player");
    }
    for name in ["Doors", "Sounds"] {
        window.get_by_label(&format!("Sub agent : {name}")).hover();
        wait_for(&mut window, "it has finished", |w| w.query_by_label_contains(&format!("{name}\nA fini")).is_some());
    }

    // What is typed there goes to no session unseen.
    window.input_mut().events.push(egui::Event::Text("nowhere".to_owned()));
    frames(&mut window);
    std::thread::sleep(Duration::from_millis(300));
    assert!(atelier.terminals().iter().all(|t| !t.screen_text().contains("nowhere")));

    // Its card comes forward; its whole discussion is one click further.
    click(&mut window, "Sub agent : Doors");
    wait_for(&mut window, "its card", |w| w.query_by_label("Fiche : Doors").is_some());
    click(&mut window, "Voir toute la discussion");
    turned(&mut window);
    assert_eq!(in_the_middle(&window), sub["terminal"].as_str().unwrap());
    assert_eq!(atelier.config()["settings"]["layout"], "roulette", "the view of the sessions is kept");
    click(&mut window, "Affichage : Équipe");
    assert!(window.query_by_label("Sub agent : Doors").is_some());
    // A session asked for from anywhere else leaves the team too.
    window.state_mut().show_terminal(&apart.id);
    turned(&mut window);
    assert_eq!(in_the_middle(&window), apart.id);
    atelier.shutdown();
}

/// Blender has its card in the team shown, like an agent, and says when its scene is being built.
#[test]
fn blender_is_in_the_team_that_is_shown() {
    let _guard = one_at_a_time();
    let world = World::blender();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on"), ("super_account", "claude")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    atelier.show_blender().unwrap();
    wait_for(&mut window, "the choice of views", |w| w.query_by_label("Affichage : Équipe").is_some());
    click(&mut window, "Affichage : Équipe");
    wait_for(&mut window, "no team yet: in the bar", |w| w.query_by_label("À part : Blender").is_some());

    atelier.open_free_session("claude").unwrap();
    atelier.open_free_session("claude").unwrap();
    let card = "Scène 3D : Blender";
    wait_for(&mut window, "its card", |w| w.query_by_label(card).is_some() && w.query_by_label_contains("Chef d'orchestre : ").is_some());
    assert!(window.query_by_label("À part : Blender").is_none(), "no longer in the bar");
    let chief = window.get_by_label_contains("Chef d'orchestre : ").rect();
    let place = window.get_by_label(card).rect();
    assert!(chief.bottom() < place.top() && (chief.center().x - place.center().x).abs() < 1.0, "{chief:?} {place:?}");

    // What it does, as its scene changes, then once it is left alone.
    window.get_by_label(card).hover();
    wait_for(&mut window, "its scene", |w| w.query_by_label_contains("Blender\nScène ouverte").is_some());
    atelier::blender::command(atelier.blender_port, "execute_code", json!({"code": "make()"}), Duration::from_secs(5)).unwrap();
    wait_for(&mut window, "being built", |w| w.query_by_label_contains("Blender\nEn construction").is_some());
    wait_for(&mut window, "left alone", |w| w.query_by_label_contains("Blender\nScène ouverte").is_some());

    // Another team is shown: Blender follows.
    click(&mut window, "À part : Session libre 2");
    turned(&mut window);
    turned(&mut window);
    assert!(window.query_by_label("Chef d'orchestre : Session libre 2").is_some() && window.query_by_label(card).is_some());

    // A click shows it in large.
    click(&mut window, card);
    turned(&mut window);
    wait_for(&mut window, "the panel", |w| blender_picture(w).is_some());
    assert!(window.query_by_label(card).is_none());
    atelier.hide_blender();
    atelier.shutdown();
}

/// A question shows on its card; the card comes forward with the end of the message and a line to answer.
#[test]
fn a_question_is_read_and_answered_from_the_team() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let chief = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || chief.prompt_box().is_some());
    wait_for(&mut window, "the choice of views", |w| w.query_by_label("Affichage : Équipe").is_some());
    click(&mut window, "Affichage : Équipe");
    let (calm, asks) = ("Chef d'orchestre : Session libre 1", "Chef d'orchestre : Session libre 1 (question)");
    assert!(window.query_by_label(calm).is_some());

    let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let folder = atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{}.jsonl", sessions[0]["conversation"].as_str().unwrap()));
    let user = |text: &str| format!("{}\n", json!({"type": "user", "message": {"content": text}}));
    let said = |text: &str| format!("{}\n", json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}));
    let story = format!("{}\n\nLe HUD est prêt.\n\nJe monte la barre de vie ?", "Un long récit. ".repeat(60));
    let mut talk = user("Refais le HUD") + &said(&story);
    fs::write(&file, &talk).unwrap();
    atelier.read_spent(); // what the monitor does every two seconds
    wait_for(&mut window, "the question", |w| w.query_by_label(asks).is_some());

    click(&mut window, asks);
    turned(&mut window);
    assert!(window.query_by_label("Fiche : Session libre 1").is_some());
    assert!(window.query_by_label_contains("Je monte la barre de vie ?").is_some() && window.query_by_label_contains("Un long récit").is_none(), "only the end");
    // Closed with Escape, what was begun is kept, and the question with it.
    window.input_mut().events.push(egui::Event::Text("Oui, ".to_owned()));
    frames(&mut window);
    window.key_press(egui::Key::Escape);
    turned(&mut window);
    assert!(window.query_by_label_contains("Fiche : ").is_none() && window.query_by_label(asks).is_some());
    click(&mut window, asks);
    turned(&mut window);
    window.input_mut().events.push(egui::Event::Text("monte-la".to_owned()));
    frames(&mut window);
    window.key_press(egui::Key::Enter);
    wait_until(&mut window, "the answer", || chief.screen_text().contains("received: Oui, monte-la"));
    turned(&mut window);
    assert!(window.query_by_label_contains("Fiche : ").is_none(), "back in its place once answered");
    talk += &(user("Oui, monte-la") + &said("C'est fait."));
    fs::write(&file, &talk).unwrap();
    atelier.read_spent();
    wait_for(&mut window, "nothing more asked", |w| w.query_by_label(calm).is_some());

    // A click beside the card closes it too.
    click(&mut window, calm);
    turned(&mut window);
    assert!(window.query_by_label_contains("C'est fait.").is_some());
    let card = window.get_by_label("Fiche : Session libre 1").rect();
    let beside = egui::pos2(card.left() - 30.0, card.center().y);
    window.event(egui::Event::PointerMoved(beside));
    for pressed in [true, false] {
        window.event(egui::Event::PointerButton { pos: beside, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        window.step();
    }
    turned(&mut window);
    assert!(window.query_by_label_contains("Fiche : ").is_none());

    // A menu: its choices are buttons, and words written instead go once it is closed.
    atelier.send_text(&chief, "show-menu");
    wait_for(&mut window, "the menu", |w| w.query_by_label(asks).is_some());
    click(&mut window, asks);
    turned(&mut window);
    assert!(window.query_by_label("Oui").is_some() && window.query_by_label("Non").is_some());
    let line = window.get_by_label("Message à Claude").rect().center();
    window.event(egui::Event::PointerMoved(line));
    for pressed in [true, false] {
        window.event(egui::Event::PointerButton { pos: line, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        window.step();
    }
    window.input_mut().events.push(egui::Event::Text("plus tard".to_owned()));
    frames(&mut window);
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    std::thread::sleep(Duration::from_millis(500));
    frames(&mut window);
    assert!(!chief.screen_text().contains("plus tard"), "not while the menu is open");
    chief.write(b"\r".to_vec()); // the fake closes its menu at the next line
    wait_until(&mut window, "the words", || chief.screen_text().contains("plus tard"));
    atelier.shutdown();
}

/// The steps an agent ticks show on its card, in each view, unless the player turned that off.
#[test]
fn a_session_shows_how_far_it_is() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let session = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || session.prompt_box().is_some());
    assert!(window.query_by_label_contains(" sur 3").is_none(), "no list, nothing made up");
    let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let folder = atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{}.jsonl", sessions[0]["conversation"].as_str().unwrap()));
    let user = |text: &str| format!("{}\n", json!({"type": "user", "message": {"content": text}}));
    let steps = |states: [&str; 3]| {
        let list: Vec<Value> = states.iter().zip(["Lire le code", "Refaire le HUD", "Tester"]).map(|(status, title)| json!({"status": status, "title": title})).collect();
        format!("{}\n", json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": states.concat(), "name": "mcp__atelier__show_steps", "input": {"steps": list}}]}}))
    };
    let mut talk = user("Refais le HUD") + &steps(["done", "in_progress", "pending"]);
    let mut tell = |more: String| {
        talk += &more;
        fs::write(&file, &talk).unwrap();
        atelier.read_spent(); // what the monitor does every two seconds
    };
    tell(String::new());
    wait_for(&mut window, "how far it is", |w| w.query_by_label("1 sur 3").is_some() && w.query_by_label("Refaire le HUD").is_some());
    atelier.change_setting("layout", "grid").unwrap();
    frames(&mut window);
    wait_for(&mut window, "the same in the grid", |w| w.query_by_label("1 sur 3").is_some());
    tell(steps(["done", "done", "done"]));
    wait_for(&mut window, "all done", |w| w.query_by_label("3 sur 3").is_some());
    // Asked for something else, the old list is no longer its own.
    tell(user("Et le menu ?"));
    wait_for(&mut window, "nothing yet", |w| w.query_by_label("3 sur 3").is_none());
    tell(steps(["done", "done", "pending"]));
    wait_for(&mut window, "the new list", |w| w.query_by_label("2 sur 3").is_some());

    let rules = atelier.paths.data.join("conductor").join("CLAUDE.md");
    let told = |file: &std::path::Path| fs::read_to_string(file).unwrap_or_default().contains("show_steps");
    let asked_before = told(&rules);
    settings(&mut window, "Apparence");
    click(&mut window, "Trait d'avancement");
    assert_eq!(atelier.config()["settings"]["progress"], "off");
    window.state_mut().show_terminal(&session.id);
    frames(&mut window);
    assert!(window.query_by_label("2 sur 3").is_none(), "gone everywhere");
    atelier.open_free_session("claude").unwrap();
    assert!(asked_before && !told(&rules), "and no session is asked for its steps any more");
    atelier.shutdown();
}

/// A page a session made opens beside its discussion, from its card or its menu. The page
/// itself needs a real window: see tools/window_check.py.
#[test]
fn a_mock_up_opens_beside_its_discussion() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "grid"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let session = atelier.open_free_session("claude").unwrap();
    atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || session.prompt_box().is_some());
    let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let folder = atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let page = folder.join("boutique.html");
    fs::write(&page, "<h1>Boutique</h1>").unwrap();
    let show = |id: &str, path: &std::path::Path, title: &str| format!("{}\n", json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": id, "name": "mcp__atelier__show_mockup",
        "input": {"path": path.to_string_lossy().replace('\\', "/"), "title": title}}]}}));
    let talk = format!("{}\n", json!({"type": "user", "message": {"content": "Une maquette ?"}})) + &show("m1", &page, "La boutique") + &show("m2", &folder.join("gone.html"), "Le menu");
    fs::write(folder.join(format!("{}.jsonl", sessions[0]["conversation"].as_str().unwrap())), talk).unwrap();
    atelier.read_spent();
    wait_for(&mut window, "its cards", |w| w.query_by_label("Ouvrir la maquette : La boutique").is_some() && w.query_by_label("Ouvrir la maquette : Le menu").is_some());
    assert!(window.query_by_label("Fermer la maquette").is_none());
    click(&mut window, "Ouvrir la maquette : La boutique");
    wait_for(&mut window, "its panel", |w| w.query_by_label("Fermer la maquette").is_some());
    let place = |label: &str| window.get_by_label(label).rect();
    let (card, close) = (place("Ouvrir la maquette : La boutique"), place("Fermer la maquette"));
    assert!(card.right() < close.left(), "the discussion beside it: {card:?} {close:?}");
    click(&mut window, "Agrandir la maquette");
    wait_for(&mut window, "all the room", |w| w.query_by_label("Réduire la maquette").is_some() && w.query_by_label("Ouvrir la maquette : La boutique").is_none());
    click(&mut window, "Réduire la maquette");
    wait_for(&mut window, "the discussion again", |w| w.query_by_label("Ouvrir la maquette : La boutique").is_some());
    click(&mut window, "Fermer la maquette");
    wait_for(&mut window, "closed", |w| w.query_by_label("Fermer la maquette").is_none());
    let rules = fs::read_to_string(atelier.paths.data.join("conductor").join("CLAUDE.md")).unwrap();
    assert!(rules.contains("show_mockup") && rules.contains("Never open it in a browser"));
    atelier.shutdown();
}

/// Messages and code are copied from their button; Ctrl+F goes from one message with the words to the next.
#[test]
fn a_chat_is_copied_from_and_looked_through() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let terminal = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || terminal.prompt_box().is_some());
    turned(&mut window);
    let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let folder = atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{}.jsonl", sessions[0]["conversation"].as_str().unwrap()));
    let user = |text: &str| format!("{}\n", json!({"type": "user", "message": {"content": text}}));
    let said = |text: &str| format!("{}\n", json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}));
    let mut text = user("Répare la **PORTE** du hub") + &said("La porte est **réparée**.\n```lua\nlocal Door = {}\nreturn Door\n```");
    for number in 0..200 {
        text += &said(&format!("Étape {number}"));
    }
    text += &user("Et la boutique ?");
    text += &said("Elle est à côté de la porte.");
    fs::write(&file, &text).unwrap();
    wait_for(&mut window, "the conversation", |w| w.query_by_label_contains("à côté de la porte").is_some());

    let copied = |window: &mut Harness<'_, App>| {
        for _ in 0..4 {
            window.step();
            let commands = &window.output().platform_output.commands;
            if let Some(text) = commands.iter().find_map(|c| match c { egui::OutputCommand::CopyText(text) => Some(text.clone()), _ => None }) {
                return text;
            }
        }
        panic!("nothing copied");
    };
    window.get_all_by_label("Copier la réponse").last().unwrap().click();
    assert_eq!(copied(&mut window), "Elle est à côté de la porte.");
    window.get_all_by_label("Copier ce que tu as écrit").last().unwrap().click();
    assert_eq!(copied(&mut window), "Et la boutique ?");

    // Without capitals or accents, the newest first, then further back than what is drawn.
    assert!(window.query_by_label_contains("du hub").is_none(), "too old to be drawn yet");
    window.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    frames(&mut window);
    window.get_by_label("Chercher dans la conversation").type_text("Porté");
    frames(&mut window);
    assert!(window.query_by_label("1 sur 3").is_some());
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    frames(&mut window);
    assert!(window.query_by_label("2 sur 3").is_some());
    let place = window.get_by_label_contains("réparée").rect();
    assert!(place.top() > 0.0 && place.bottom() < 1100.0, "brought into sight: {place:?}");
    window.get_by_label("Copier le code").click();
    assert_eq!(copied(&mut window), "local Door = {}\nreturn Door");
    click(&mut window, "Résultat plus ancien");
    assert!(window.query_by_label("3 sur 3").is_some());
    assert!(window.query_by_label_contains("du hub").is_some());
    click(&mut window, "Résultat plus ancien");
    assert!(window.query_by_label("1 sur 3").is_some(), "round to the newest");
    click(&mut window, "Résultat plus récent");
    assert!(window.query_by_label("3 sur 3").is_some());
    // Something new is said: the one looked at stays.
    text += &said("Une autre porte.");
    fs::write(&file, &text).unwrap();
    wait_for(&mut window, "the new one counted", |w| w.query_by_label("4 sur 4").is_some());
    window.get_by_label("Chercher dans la conversation").focus();
    window.get_by_label("Chercher dans la conversation").type_text("zzz");
    frames(&mut window);
    assert!(window.query_by_label("rien trouvé").is_some());
    window.key_press(egui::Key::Escape);
    frames(&mut window);
    assert!(window.query_by_label("Chercher dans la conversation").is_none());
    window.get_by_label("Message à Claude").type_text("retour");
    frames(&mut window);
    assert_eq!(window.get_by_label("Message à Claude").value().unwrap_or_default(), "retour", "the keyboard is back in the line");
    assert!(!terminal.screen_text().contains("zzz"));
    atelier.shutdown();
}

/// Two chats side by side, one bar: it writes to the one the player works in.
#[test]
fn the_bar_writes_to_the_session_worked_in_of_two() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    frames(&mut window);
    let (left, right) = (atelier.open_free_session("claude").unwrap(), atelier.open_free_session("claude").unwrap());
    wait_until(&mut window, "their input lines", || left.prompt_box().is_some() && right.prompt_box().is_some());
    turned(&mut window);
    click(&mut window, "Côte à côte");
    click(&mut window, &format!("Mettre à côté : {}", right.spec.title));
    turned(&mut window);
    assert_eq!(window.query_all_by_label("Message à Claude").count(), 1, "one bar for both");
    let places = window.state().pane_places();
    let says = |window: &mut Harness<'_, App>, words: &str| {
        let field = window.get_by_label("Message à Claude");
        field.focus();
        field.type_text(words);
        window.key_press(egui::Key::Enter);
        frames(window);
    };
    tap(&mut window, places[1].1.center());
    assert!(window.query_by_label(&format!("Destinataire : {}", right.spec.title)).is_some());
    says(&mut window, "pour-la-droite");
    wait_until(&mut window, "the right one has it", || right.screen_text().contains("pour-la-droite"));
    tap(&mut window, places[0].1.center());
    says(&mut window, "pour-la-gauche");
    wait_until(&mut window, "the left one has it", || left.screen_text().contains("pour-la-gauche"));
    assert!(!left.screen_text().contains("pour-la-droite") && !right.screen_text().contains("pour-la-gauche"));
    assert_eq!(window.state().pane_places().len(), 2, "both still there");
    atelier.shutdown();
}

/// A chat and Blender's scene, side by side: both live, and the bar stays the chat's.
#[test]
fn a_chat_and_blender_stay_side_by_side() {
    let _guard = one_at_a_time();
    let world = World::blender();
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        world.atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let chat = world.atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || chat.prompt_box().is_some());
    world.atelier.show_blender().unwrap();
    wait_for(&mut window, "Blender in the row", |w| w.query_by_label("Aller à Blender").is_some());
    click(&mut window, "Côte à côte");
    click(&mut window, "Mettre à côté : Blender");
    wait_for(&mut window, "the scene", |w| w.query_by_label_contains("Vue de Blender, image ").is_some());
    let places = window.state().pane_places();
    assert_eq!(places[1].0, atelier::ui::Pane::Blender);
    tap(&mut window, places[1].1.center());
    assert!(window.query_by_label_contains("(chef)").is_none(), "turning the scene does not change who is written to");
    let field = window.get_by_label("Message à Claude");
    field.focus();
    field.type_text("plus-haut");
    window.key_press(egui::Key::Enter);
    wait_until(&mut window, "the chat has it", || chat.screen_text().contains("plus-haut"));
    assert_eq!(window.state().pane_places().len(), 2);
    // The other way round, the chat is still the one written to.
    click(&mut window, "Côte à côte");
    click(&mut window, "Échanger les deux places");
    turned(&mut window);
    assert_eq!(window.state().pane_places()[0].0, atelier::ui::Pane::Blender);
    assert!(window.query_by_label("Message à Claude").is_some());
    world.atelier.shutdown();
}

#[test]
fn the_logo_opens_the_window_then_leaves_it_to_the_player() {
    let _guard = one_at_a_time();
    let world = World::new();
    let app = App::new(world.atelier.clone(), None).with_opening();
    let mut window = Harness::builder().with_size(egui::vec2(1400.0, 1100.0)).with_step_dt(1.0 / 60.0).build_ui_state(|ui, app: &mut App| {
        app.tick(ui.ctx());
        app.draw(ui);
    }, app);
    frames(&mut window);
    assert!(window.state().is_opening());
    // A click on it goes to nothing behind: it only skips the logo.
    window.get_by_label("Nouvelle tâche").click();
    frames(&mut window);
    assert!(!window.state().is_opening(), "skipped");
    assert!(window.query_by_label("Lancer").is_none(), "the button behind was not clicked");
    window.get_by_label("Nouvelle tâche").click();
    frames(&mut window);
    assert!(window.query_by_label("Lancer").is_some(), "it is now");

    // Left alone, it ends by itself.
    let app = App::new(world.atelier.clone(), None).with_opening();
    let mut window = Harness::builder().with_size(egui::vec2(1400.0, 1100.0)).with_step_dt(1.0 / 60.0).build_ui_state(|ui, app: &mut App| app.draw(ui), app);
    for _ in 0..60 {
        window.step();
    }
    assert!(window.state().is_opening(), "still there after a second");
    for _ in 0..100 {
        window.step();
    }
    assert!(!window.state().is_opening(), "gone before three");

    // Not with the moving background turned off.
    world.atelier.change_setting("motion", "off").unwrap();
    assert!(!App::new(world.atelier.clone(), None).with_opening().is_opening());
}

/// The foot of the menu opens the page of the plans: their limits, what they are worth, and each stretch
/// of five hours, from the file the app keeps. The same in every finish.
#[test]
fn the_plans_have_their_page_in_every_finish() {
    let _guard = one_at_a_time();
    let world = World::new();
    fs::write(format!("{}.usage", world.cli_log.display()), "x").unwrap();
    world.atelier.read_usage();
    let stretch = |ai: &str, day: u32, used: f64, total: u64| json!({"ia": ai, "date": "2026-12-01 10:00",
        "debut": format!("2026-12-{day:02} 09:00"), "fin": format!("2026-12-{day:02} 14:00"), "fin_unix": 1_796_000_000 + u64::from(day) * 86_400, "pourcentage_5h": used,
        "tokens_5h": {"total": total, "entree": total / 2, "sortie": total / 2, "cache_relu": 0, "par_modele": if total > 0 { json!({"Opus 5.6": total}) } else { json!({}) }}});
    let mut lines = vec![stretch("Claude", 3, 42.0, 1_510_000), stretch("Claude", 4, 9.0, 0), stretch("Antigravity Gemini", 4, 22.0, 1_120_000), json!({"ia": "Claude"})];
    lines.push(stretch("Claude", 5, 61.0, 2_230_000));
    let file = world.atelier.paths.data.join("consommation.json");
    let write = |lines: &[Value]| fs::write(&file, json!({"estimations": {"Claude": {"5h": {"tokens_pour_100": 3_642_260, "mesures": 2}, "semaine": {"tokens_pour_100": null, "mesures": 0}}}, "tranches": lines}).to_string()).unwrap();
    write(&lines);

    for finish in ["usual", "glass", "performance"] {
        world.atelier.change_setting("finish", finish).unwrap();
        world.atelier.change_setting("page", "work").unwrap();
        let mut window = world.window();
        frames(&mut window);
        open_consumption(&mut window);
        assert_eq!(world.atelier.config()["settings"]["page"], "usage", "{finish}: there again next time");
        wait_for(&mut window, "the estimate", |w| w.query_by_label("100 % ≈ 3,6\u{a0}M de tokens").is_some());
        assert!(window.query_by_label("Estimation faite sur 2 tranches").is_some());
        assert!(window.query_by_label("100 % ≈ on ne sait pas encore").is_some(), "the week's");
        // The last one first, then the one clicked.
        assert_eq!(window.query_all_by_label("2,2\u{a0}M").count(), 2, "{finish}");
        click(&mut window, "3 décembre, 09:00 → 14:00 : 42 %");
        frames(&mut window);
        assert_eq!(window.query_all_by_label("1,5\u{a0}M").count(), 2, "{finish}: in all, and for its model");
        click(&mut window, "4 décembre, 09:00 → 14:00 : 9 %");
        frames(&mut window);
        assert!(window.query_by_label_contains("Rien n'a été fait sur ce PC").is_some(), "{finish}");
        click(&mut window, "Antigravity · Gemini");
        frames(&mut window);
        assert!(window.query_by_label("4 décembre, 09:00 → 14:00 : 22 %").is_some(), "{finish}");
        assert!(window.query_by_label_contains(": 42 %").is_none(), "{finish}: only its own");
        // Escape goes back to the sessions.
        window.key_press(egui::Key::Escape);
        frames(&mut window);
        assert_eq!(world.atelier.config()["settings"]["page"], "work", "{finish}");
    }

    // Broken by hand: the last figures stay, and nothing else does wrong.
    let mut window = world.window();
    open_consumption(&mut window);
    wait_for(&mut window, "the estimate", |w| w.query_by_label_contains("3,6").is_some());
    fs::write(&file, "{broken").unwrap();
    std::thread::sleep(Duration::from_millis(2300));
    frames(&mut window);
    assert!(window.query_by_label_contains("3,6").is_some());
    world.atelier.shutdown();
}

/// The three finishes are chosen in the settings, and do the same things; with glass, a discussion goes under the roulette's controls or stops above them, from a button.
#[test]
fn the_window_is_dressed_in_glass_or_without_effects() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    for (key, value) in [("finish", "gold"), ("medals", "square"), ("overlap", "")] {
        assert!(atelier.change_setting(key, value).is_err(), "{key} {value}");
    }
    let mut window = world.window();
    let session = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || session.prompt_box().is_some());
    window.state_mut().show_terminal(&session.id);
    turned(&mut window);
    let (over, above) = ("Laisser la discussion passer derrière les commandes", "Arrêter la discussion au-dessus des commandes");
    assert!(window.query_by_label("Actions de la session").is_some() && window.query_by_label(over).is_none(), "nothing goes under what is not glass");

    for (label, finish) in [("Verre", "glass"), ("Performance", "performance"), ("Classique", "usual"), ("Verre", "glass")] {
        settings(&mut window, "Apparence");
        click(&mut window, label);
        frames(&mut window);
        assert_eq!(atelier.config()["settings"]["finish"], finish);
        assert!(window.query_by_label("Dans une barre").is_some(), "{finish}: the icons' choice");
        window.state_mut().show_terminal(&session.id);
        turned(&mut window);
        for view in ["Équipe", "Grille", "Roulette"] {
            click(&mut window, &format!("Affichage : {view}"));
            frames(&mut window);
        }
        window.state_mut().show_terminal(&session.id);
        turned(&mut window);
        assert!(window.query_by_label("Actions de la session").is_some(), "{finish}");
        assert_eq!(window.query_by_label(over).is_some(), finish == "glass");
        assert!(window.query_by_label("Message à Claude").is_some(), "{finish}: still written to");
    }

    // The card's end, against the line to write in.
    let end = |w: &Harness<'_, App>| w.state().pane_places()[0].1.bottom();
    let line = |w: &Harness<'_, App>| w.get_by_label("Message à Claude").rect().top();
    assert!(end(&window) < line(&window), "above the controls, as it always was");
    click(&mut window, over);
    turned(&mut window);
    assert_eq!(atelier.config()["settings"]["overlap"], "on");
    assert!(end(&window) > line(&window), "under them");
    let field = window.get_by_label("Message à Claude");
    field.focus();
    field.type_text("par-dessus");
    window.key_press(egui::Key::Enter);
    frames(&mut window);
    wait_until(&mut window, "what is written over it", || session.screen_text().contains("par-dessus"));
    // The terminal itself is never covered.
    click(&mut window, "Actions de la session");
    click(&mut window, "Voir le terminal");
    turned(&mut window);
    assert!(end(&window) < window.get_by_label_contains("Aller à ").rect().top(), "a terminal stays above");
    click(&mut window, "Actions de la session");
    click(&mut window, "Voir le chat");
    turned(&mut window);
    assert!(end(&window) > line(&window));
    // A question opens over the bar: the card stays where it is.
    atelier.send_text(&session, "show-menu");
    wait_until(&mut window, "its question", || session.view()["asking"] == true);
    turned(&mut window);
    assert!(end(&window) > line(&window) && window.query_by_label("Oui").is_some());
    assert!(window.get_by_label("Oui").rect().bottom() < line(&window), "over the line");
    session.write(b"\r".to_vec()); // the fake closes its menu at the next line
    wait_until(&mut window, "answered", || session.view()["asking"] != true);
    turned(&mut window);
    assert!(end(&window) > line(&window), "under them again");
    click(&mut window, above);
    turned(&mut window);
    assert_eq!(atelier.config()["settings"]["overlap"], "off");
    assert!(end(&window) < line(&window), "and back above");

    // The bar of icons goes with it, until the player says otherwise.
    atelier.change_setting("medals", "bar").unwrap();
    frames(&mut window);
    turned(&mut window);
    assert!(window.query_all_by_label_contains("Aller à ").count() == 1 && window.query_by_label(over).is_some());
    atelier.shutdown();
}

/// The settings are tiles; each opens its subject in panels that take the room there is.
#[test]
fn the_settings_open_by_subject_and_follow_the_window() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    let subjects = [("Apparence", "Couleur principale"), ("Comptes", "Ajouter un compte"), ("Agents", "Agents locaux"),
                    ("Sons et alertes", "Volume"), ("Skills", "Skills"), ("Mises à jour", "Mettre à jour Claude Code")];
    for (subject, holds) in subjects {
        settings(&mut window, subject);
        assert!(window.query_by_label(holds).is_some(), "{subject}");
        assert!(window.query_by_label("Réglages : Apparence").is_none(), "{subject}: alone on the page");
    }
    // Back to the tiles: its button, then Escape.
    click(&mut window, "‹  Paramètres");
    frames(&mut window);
    click(&mut window, "Réglages : Apparence");
    frames(&mut window);
    window.key_press(egui::Key::Escape);
    frames(&mut window);
    click(&mut window, "Réglages : Apparence");
    frames(&mut window);
    // Side by side with room, one under the other without, never past the edge.
    let place = |w: &Harness<'_, App>, label: &str| w.get_by_label(label).rect();
    assert!(place(&window, "Style").right() < place(&window, "Thème").left());
    for (label, key, value) in [("Vue : Roulette", "layout", "roulette"), ("Clair et doux", "theme", "light"), ("Sombre", "theme", "dark"), ("Verre", "finish", "glass"),
                                ("Dans une barre", "medals", "bar"), ("Discussion derrière les commandes", "overlap", "off")] {
        click(&mut window, label);
        frames(&mut window);
        assert_eq!(world.atelier.config()["settings"][key], value, "{label}");
    }
    window.set_size(egui::vec2(760.0, 1100.0));
    frames(&mut window);
    let (style, colour) = (place(&window, "Style"), place(&window, "Thème"));
    assert!(style.bottom() < colour.top() && (style.left() - colour.left()).abs() < 1.0, "{style} {colour}");
    for label in ["Verre", "Performance", "Clair et doux", "Dans une barre", "Discussion derrière les commandes"] {
        assert!(place(&window, label).right() < 760.0, "{label}");
    }
    world.atelier.shutdown();
}

/// Home is always one click away: what is open goes on, and is one click away from there.
#[test]
fn the_home_page_lists_what_is_open_and_goes_there() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    let session = world.atelier.open_free_session("claude").unwrap();
    window.state_mut().show_terminal(&session.id);
    frames(&mut window);
    for finish in ["usual", "glass", "performance"] {
        world.atelier.change_setting("finish", finish).unwrap();
        wait_for(&mut window, "the finish", |_| atelier::theme::finish() == atelier::theme::finish_named(finish));
        click(&mut window, "Accueil");
        frames(&mut window);
        for way in ["Nouvelle tâche", "Session libre", "Nouveau super agent", "Nouvel agent local"] {
            assert!(window.query_by_label(&format!("Commencer : {way}")).is_some(), "{finish}: {way}");
        }
        assert!(session.alive(), "it goes on");
        window.get_by_label_contains("Y aller : ").click();
        frames(&mut window);
        assert!(window.query_by_label_contains("Y aller : ").is_none(), "{finish}: there");
        assert_eq!(world.atelier.config()["settings"]["page"], "work");
    }
    world.atelier.shutdown();
}

/// In glass, a chat's head is a band over its conversation: its menu answers there, and a terminal keeps the plain head.
#[test]
fn the_band_over_a_chat_keeps_its_menu() {
    let _guard = one_at_a_time();
    let world = World::new();
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on"), ("finish", "glass")] {
        world.atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let session = world.atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || session.prompt_box().is_some());
    for layout in ["roulette", "grid"] {
        world.atelier.change_setting("layout", layout).unwrap();
        wait_for(&mut window, "its menu", |w| w.query_by_label("Actions de la session").is_some());
        turned(&mut window);
        click(&mut window, "Actions de la session");
        frames(&mut window);
        click(&mut window, "Voir le terminal");
        wait_for(&mut window, "its terminal", |w| w.query_by_label("La conversation apparaîtra ici dès le premier message.").is_none());
        click(&mut window, "Actions de la session");
        frames(&mut window);
        click(&mut window, "Voir le chat");
        wait_for(&mut window, "its chat again", |w| w.query_by_label("La conversation apparaîtra ici dès le premier message.").is_some());
    }
    world.atelier.shutdown();
}

/// The tick at a session's head puts it away, a task as a free session, as a roulette and as a grid, in every finish.
#[test]
fn a_session_is_finished_from_its_head() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.change_setting("aesthetic", "on").unwrap();
    let mut window = world.window();
    let finish = "Terminer cette discussion";
    for (layout, look) in [("roulette", "glass"), ("grid", "usual"), ("roulette", "performance")] {
        world.atelier.change_setting("layout", layout).unwrap();
        world.atelier.change_setting("finish", look).unwrap();
        let task = world.atelier.start_task("Fix the jump", Some("Demo"), Vec::new(), None).unwrap();
        let ident = task["id"].as_str().unwrap().to_owned();
        for free in [false, true] {
            if free {
                world.atelier.open_free_session("claude").unwrap();
            }
            let session = world.atelier.terminals().pop().unwrap();
            window.state_mut().show_terminal(&session.id);
            wait_for(&mut window, "its tick", |w| w.query_by_label(finish).is_some());
            turned(&mut window);
            let (tick, menu) = (window.get_by_label(finish).rect(), window.get_by_label(ACTIONS).rect());
            assert!(tick.right() <= menu.left() && (tick.center().y - menu.center().y).abs() < 3.0, "{layout} {look}: beside the menu, {tick:?} {menu:?}");
            // One at work asks first.
            wait_until(&mut window, "at rest", || session.view()["working"] != true);
            click(&mut window, finish);
            if window.query_by_label("Oui").is_some() {
                click(&mut window, "Oui");
            }
            wait_until(&mut window, "closed", || world.atelier.terminals().is_empty());
        }
        assert!(world.atelier.task_view(&ident).unwrap()["finished"].is_number(), "{layout} {look}");
        assert!(world.atelier.state()["free_sessions"].as_array().unwrap().iter().all(|s| s["finished"].is_number()), "{layout} {look}");
    }
    world.atelier.shutdown();
}

/// At home, a session that asks the player comes before the others with its question, and goes there.
#[test]
fn the_home_page_puts_what_asks_first() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    let first = world.atelier.open_free_session("claude").unwrap();
    let asks = world.atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "both ready", || first.prompt_box().is_some() && asks.prompt_box().is_some());
    click(&mut window, "Accueil");
    *asks.last_words.lock().unwrap() = atelier::terminal::LastWords { text: "C'est fait. Je continue ?".to_owned(), question: true, for_chief: false };
    let answer = format!("Répondre : {}", asks.spec.title);
    wait_for(&mut window, "the question", |w| w.query_by_label(&answer).is_some());
    let (card, other) = (window.get_by_label(&answer).rect(), window.get_by_label(&format!("Y aller : {}", first.spec.title)).rect());
    assert!(card.bottom() <= other.top() && card.width() > other.width() * 1.5, "over the others, the whole width: {card:?} {other:?}");
    click(&mut window, &answer);
    frames(&mut window);
    assert_eq!(world.atelier.config()["settings"]["page"], "work");
    world.atelier.shutdown();
}

/// Maximized, Windows' title bar goes; the pointer kept against the top edge brings the app's own.
#[test]
fn maximized_the_title_bar_goes_and_comes_back_at_the_edge() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    let sent = |window: &Harness<'_, App>| window.output().viewport_output.values().flat_map(|v| v.commands.clone()).collect::<Vec<_>>();
    let point = |window: &mut Harness<'_, App>, y: f32| window.event(egui::Event::PointerMoved(egui::pos2(500.0, y)));
    window.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(true);
    window.step();
    assert!(sent(&window).contains(&egui::ViewportCommand::Decorations(false)), "{:?}", sent(&window));
    point(&mut window, 20.0);
    frames(&mut window);
    assert!(window.query_by_label("Fermer la fenêtre").is_none(), "only against the edge");
    point(&mut window, 0.0);
    wait_for(&mut window, "the bar", |w| w.query_by_label("Fermer la fenêtre").is_some());
    wait_for(&mut window, "the bar in place", |w| w.get_by_label("Fermer la fenêtre").rect().top() == 0.0);
    point(&mut window, 300.0);
    wait_for(&mut window, "the bar gone", |w| w.query_by_label("Fermer la fenêtre").is_none());
    point(&mut window, 0.0);
    wait_for(&mut window, "the bar again", |w| w.query_by_label("Restaurer la fenêtre").is_some_and(|b| b.rect().top() == 0.0));
    let place = window.get_by_label("Restaurer la fenêtre").rect().center();
    let mut asked = Vec::new();
    for pressed in [true, false] {
        window.event(egui::Event::PointerMoved(place));
        window.event(egui::Event::PointerButton { pos: place, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        window.step();
        asked.extend(sent(&window));
    }
    assert!(asked.contains(&egui::ViewportCommand::Maximized(false)), "{asked:?}");
    window.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(false);
    window.step();
    assert!(sent(&window).contains(&egui::ViewportCommand::Decorations(true)), "{:?}", sent(&window));
    world.atelier.shutdown();
}

/// The quiet grey stays easy to read on every background, in both themes: 4.5 to 1 at least.
#[test]
fn the_quiet_words_can_be_read_everywhere() {
    use atelier::theme;
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    let light = |c: egui::Color32| {
        let part = |v: u8| { let v = v as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
        0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
    };
    for name in ["light", "dark"] {
        world.atelier.change_setting("theme", name).unwrap();
        wait_for(&mut window, "the theme", |_| theme::is_light() == (name == "light"));
        for behind in [theme::DEEP(), theme::PANEL(), theme::SIDE(), theme::CARD(), theme::IDLE(), theme::HOVER()] {
            let (a, b) = (light(theme::WEAK()), light(behind));
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 4.5, "{name}, on {behind:?}: {ratio}");
        }
    }
    world.atelier.shutdown();
}

/// A bigger text makes all of it bigger, as far as the window has room; the keys do it too.
#[test]
fn the_text_grows_as_far_as_the_window_allows() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    frames(&mut window);
    assert_eq!(window.ctx.zoom_factor(), 1.0);
    let whole = window.ctx.content_rect().size();
    let most = (whole.x / 900.0).min(whole.y / 560.0).max(1.0);
    world.atelier.change_setting("text_size", "110").unwrap();
    wait_for(&mut window, "a bigger text", |w| (w.ctx.zoom_factor() - most.min(1.1)).abs() < 0.01);
    world.atelier.change_setting("text_size", "200").unwrap();
    wait_for(&mut window, "no more than fits", |w| (w.ctx.zoom_factor() - most.min(2.0)).abs() < 0.01);
    assert!(world.atelier.change_setting("text_size", "900").is_err());
    window.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num0);
    wait_for(&mut window, "back to usual", |w| w.ctx.zoom_factor() == 1.0);
    assert_eq!(world.atelier.config()["settings"]["text_size"], "100");
    world.atelier.shutdown();
}

/// A table and links in an answer: drawn as such, found by their words, and opened in the browser.
#[test]
fn a_chat_shows_tables_and_links() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let terminal = atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || terminal.prompt_box().is_some());
    turned(&mut window);
    let sessions: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("free_sessions.json")).unwrap()).unwrap();
    let folder = atelier.paths.claude_home.join("projects").join("somewhere");
    fs::create_dir_all(&folder).unwrap();
    let wide = "une colonne vraiment longue ".repeat(4);
    let text = format!("Les armes :\n\n| Arme | Dégâts |\n|---|---|\n| Arc | 55 |\n| Fusil | 7 |\n\n{}\n{}\n{}\n\nVoir la [doc](https://exemple.fr/doc) et [Armes.luau](src/Armes.luau:42).",
                       format!("| {wide} ").repeat(9) + "|", "|---".repeat(9) + "|", "| x ".repeat(9) + "|");
    fs::write(folder.join(format!("{}.jsonl", sessions[0]["conversation"].as_str().unwrap())),
              format!("{}\n", json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}))).unwrap();
    wait_for(&mut window, "the answer", |w| w.query_by_label("Les armes :").is_some());
    frames(&mut window);
    let place = |w: &Harness<'_, App>, label: &str| w.get_by_label(label).rect();
    let (arc, fusil, hurt, less, head) = (place(&window, "Arc"), place(&window, "Fusil"), place(&window, "55"), place(&window, "7"), place(&window, "Dégâts"));
    assert!(arc.bottom() < fusil.top() && (arc.left() - fusil.left()).abs() < 1.0, "one under the other: {arc:?} {fusil:?}");
    assert!((hurt.right() - less.right()).abs() < 1.5 && (hurt.right() - head.right()).abs() < 1.5, "numbers on the right: {hurt:?} {less:?} {head:?}");
    let copy = window.get_all_by_label("Copier la réponse").last().unwrap().rect();
    assert!(copy.right() < 1400.0, "a wide table does not push the bubble out of the window: {copy:?}");
    assert!(window.query_by_label("Armes.luau · ligne 42").is_some() && window.query_by_label_contains("](").is_none());
    window.get_by_label("doc").click();
    let mut opened = None;
    for _ in 0..4 {
        window.step();
        opened = opened.or(window.output().platform_output.commands.iter().find_map(|c| match c { egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()), _ => None }));
    }
    assert_eq!(opened.as_deref(), Some("https://exemple.fr/doc"));
    world.atelier.shutdown();
}

/// The pointer going over the buttons opens no hint on its way, even just after one showed.
#[test]
fn a_passing_pointer_flashes_no_hint() {
    let _guard = one_at_a_time();
    let world = World::new();
    let app = App::new(world.atelier.clone(), None);
    let mut window = Harness::builder().with_size(egui::vec2(1400.0, 1100.0)).with_step_dt(1.0 / 60.0).build_ui_state(|ui, app: &mut App| app.draw(ui), app);
    // The style alone: the fonts would be missing to the other tests' windows.
    atelier::theme::set_light(&window.ctx, false);
    frames(&mut window);
    let hints = |w: &Harness<'_, App>| w.ctx.memory(|m| m.areas().visible_layer_ids().iter().filter(|l| l.order == egui::Order::Tooltip).count());
    let (rest, next) = (window.get_by_label("Session libre").rect().center(), window.get_by_label("Autres façons de commencer").rect().center());
    window.hover_at(rest);
    for _ in 0..80 {
        window.step();
    }
    assert_eq!(hints(&window), 1, "a pointer at rest has its hint");
    for step in 0..10 {
        window.hover_at(next + egui::vec2(step as f32, 0.0));
        window.step();
        // The first one takes a moment to go.
        assert!(step < 3 || hints(&window) == 0, "a hint on the way, at {step}");
    }
    world.atelier.shutdown();
}

/// While the app builds itself, what it says stays in its panel, beside the others.
#[test]
fn the_update_keeps_to_its_panel() {
    let _guard = one_at_a_time();
    let world = World::new();
    let mut window = world.window();
    *world.atelier.app_update.lock().unwrap() = serde_json::json!({"step": "installing", "said": "", "commits": []});
    settings(&mut window, "Mises à jour");
    wait_for(&mut window, "the building", |w| w.query_by_label_contains("Téléchargement et compilation").is_some());
    frames(&mut window);
    let (says, beside) = (window.get_by_label_contains("Téléchargement et compilation").rect(), window.get_by_label("Mettre à jour Claude Code").rect());
    assert!(says.right() < beside.left() || beside.top() > says.bottom(), "{says:?} {beside:?}");
    world.atelier.shutdown();
}

/// The version before is offered with its date; when it does not start, everything is put back.
#[test]
fn the_version_before_can_be_put_back() {
    let _guard = one_at_a_time();
    let world = World::new();
    let source = world.top.join("built");
    let folder = source.join("rust/target/release");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(source.join(".git")).unwrap();
    fs::write(source.join("rust/Cargo.toml"), "").unwrap();
    let mut window = world.window();
    fs::write(folder.join("Ai-telier.exe"), "now").unwrap();
    settings(&mut window, "Mises à jour");
    assert!(window.query_by_label("Revenir à la version d'avant").is_none(), "nothing kept, nothing offered");

    let dated = |name: &str, text: &str, days: u64| {
        fs::write(folder.join(name), text).unwrap();
        let at = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
        fs::File::options().write(true).open(folder.join(name)).unwrap().set_modified(at).unwrap();
    };
    dated("Ai-telier.old-1.exe", "before", 3);
    wait_for(&mut window, "the way back", |w| w.query_by_label("Revenir à la version d'avant").is_some());
    *world.atelier.app_update.lock().unwrap() = json!({"step": "ready", "said": "", "commits": []});
    frames(&mut window);
    assert!(window.query_by_label("Revenir à la version d'avant").is_none(), "not while an update waits");
    assert!(world.atelier.swap_app_version().is_err());
    *world.atelier.app_update.lock().unwrap() = json!({"step": "latest", "said": "L'Ai-telier est à jour.", "commits": []});
    frames(&mut window);

    // These are no programs: starting the one put back fails, and it is undone.
    assert!(world.atelier.swap_app_version().unwrap_err().to_string().contains("n'a pas démarré"));
    assert_eq!(fs::read_to_string(folder.join("Ai-telier.exe")).unwrap(), "now");
    assert!(!world.atelier.quitting.load(std::sync::atomic::Ordering::SeqCst));
    click(&mut window, "Revenir à la version d'avant");
    frames(&mut window);
    assert!(window.query_by_label_contains("Revenir à la version d'avant ?").is_some(), "asked first");

    // Gone back already: the newer one is offered, and nothing says this one is up to date.
    dated("Ai-telier.exe", "now", 9);
    let mut window = world.window();
    settings(&mut window, "Mises à jour");
    assert!(window.query_by_label("Reprendre la version récente").is_some());
    assert!(window.query_by_label("L'Ai-telier est à jour.").is_none());
    world.atelier.shutdown();
}

/// Whatever the finish, the same buttons at the same place: in the menu, folded or not, and over a session.
#[test]
fn every_button_keeps_its_place_in_every_finish() {
    let _guard = one_at_a_time();
    let world = World::new();
    for (key, value) in [("layout", "roulette"), ("aesthetic", "on")] {
        world.atelier.change_setting(key, value).unwrap();
    }
    let mut window = world.window();
    let session = world.atelier.open_free_session("claude").unwrap();
    wait_until(&mut window, "its input line", || session.prompt_box().is_some());
    window.state_mut().show_terminal(&session.id);
    let menu = ["Replier le menu", "Thème clair", "Nouvelle tâche", "Autres façons de commencer", "Accueil", "Travail", "Mes projets", "Modèles 3D",
                "Consommation", "Connexions", "Modèle local", "Terminal", "Paramètres", "Arrêter", "Affichage : Équipe", "Affichage : Roulette", "Affichage : Grille", "Projet récent : Demo"];
    let folded = ["Déplier le menu", "Accueil"];
    let mut first: Vec<egui::Rect> = Vec::new();
    // Glass first: a test window wears its spacing only once a finish is chosen.
    for finish in ["glass", "usual", "performance"] {
        world.atelier.change_setting("finish", finish).unwrap();
        wait_for(&mut window, "the finish", |w| atelier::theme::finish() == atelier::theme::finish_named(finish) && w.query_by_label("Replier le menu").is_some());
        turned(&mut window);
        let mut places: Vec<egui::Rect> = menu.iter().map(|name| window.query_by_label(name).unwrap_or_else(|| panic!("{finish}: no {name}")).rect()).collect();
        assert!(window.query_by_label("Actions de la session").is_some(), "{finish}");
        click(&mut window, "Replier le menu");
        turned(&mut window);
        places.extend(folded.iter().map(|name| window.get_by_label(name).rect()));
        // Not by a click in the middle of the bubble: Home is there.
        world.atelier.change_setting("side", "open").unwrap();
        turned(&mut window);
        if first.is_empty() {
            first = places;
            continue;
        }
        for (name, (was, is)) in menu.iter().chain(&folded).zip(first.iter().zip(&places)) {
            assert!((was.center() - is.center()).length() < 2.0, "{finish}: {name} moved from {was:?} to {is:?}");
        }
    }
    world.atelier.shutdown();
}

/// Each account signed in adds its line at the foot of the menu, four at most, and leaves with its login.
#[test]
fn each_account_added_has_its_line_at_the_foot() {
    let _guard = one_at_a_time();
    let world = World::new();
    fs::write(format!("{}.usage", world.cli_log.display()), "x").unwrap();
    fs::write(format!("{}.signed-in", world.cli_log.display()), "x").unwrap();
    let homes: Vec<PathBuf> = (1..=4).map(|at| {
        let home = world.atelier.add_account(&format!("Perso {at}"), "claude").unwrap().home.unwrap();
        fs::write(home.join("used"), format!("{}", at * 10)).unwrap();
        home
    }).collect();
    let mut window = world.window();
    let read = || { world.atelier.refresh_logins(); world.atelier.read_usage(); };
    read();
    wait_for(&mut window, "the first account", |w| w.query_by_label("Claude, 5 heures : 12 %").is_some());
    assert!(window.query_by_label_contains("Perso").is_none(), "not signed in yet");
    for (at, home) in homes.iter().enumerate() {
        fs::write(home.join("signed-in"), "x").unwrap();
        read();
        let label = format!("Perso {}, 5 heures : {} %", at + 1, (at + 1) * 10);
        if at < 3 {
            wait_for(&mut window, &label, |w| w.query_by_label(&label).is_some());
        } else {
            std::thread::sleep(Duration::from_millis(1200));
            turned(&mut window);
            assert!(window.query_by_label(&label).is_none(), "four at most");
        }
    }
    // The fifth is on the page, with the others.
    open_consumption(&mut window);
    click(&mut window, "Compte · Perso 4");
    frames(&mut window);
    assert!(window.query_by_label("40 %").is_some());
    // One signed out makes room for it.
    fs::remove_file(homes[0].join("signed-in")).unwrap();
    read();
    wait_for(&mut window, "the last account", |w| w.query_by_label("Perso 4, 5 heures : 40 %").is_some());
    assert!(window.query_by_label_contains("Perso 1").is_none());
    world.atelier.shutdown();
}

/// The foot of the menu: the plans, that unfold, then icons that all have a name.
#[test]
fn the_foot_of_the_menu_is_plans_and_icons() {
    let _guard = one_at_a_time();
    let world = World::new();
    world.atelier.change_setting("finish", "glass").unwrap();
    let mut window = world.window();
    frames(&mut window);
    let places: Vec<egui::Rect> = ["Connexions", "Modèle local", "Terminal", "Paramètres", "Arrêter"].iter().map(|name| window.get_by_label(name).rect()).collect();
    for pair in places.windows(2) {
        assert!(pair[0].right() <= pair[1].left() && (pair[0].top() - pair[1].top()).abs() < 1.0, "in a row: {places:?}");
    }
    assert!(window.get_by_label("Consommation").rect().bottom() <= places[0].top());
    assert!(window.query_by_label_contains("Codex").is_none() && window.query_by_label_contains("pas de relevé").is_none(), "only what is linked");

    // The five hours first; a click adds the week, another one folds it again.
    fs::write(format!("{}.usage", world.cli_log.display()), "x").unwrap();
    world.atelier.read_usage();
    wait_for(&mut window, "Claude's five hours", |w| w.query_by_label("Claude, 5 heures : 12 %").is_some());
    assert!(window.query_by_label("Claude, Semaine : 24 %").is_none());
    click(&mut window, "Consommation");
    turned(&mut window);
    assert!(window.query_by_label("Claude, 5 heures : 12 %").is_some() && window.query_by_label("Claude, Semaine : 24 %").is_some());
    let button = window.get_by_label("Voir tout le détail").rect();
    assert!(button.bottom() <= window.get_by_label("Connexions").rect().top(), "over the icons: {button:?}");
    assert_ne!(world.atelier.config()["settings"]["page"], "usage", "unfolding opens no page");
    click(&mut window, "Voir tout le détail");
    frames(&mut window);
    assert_eq!(world.atelier.config()["settings"]["page"], "usage");
    window.get_by_label("Consommation").click();
    turned(&mut window);
    assert!(window.query_by_label("Claude, Semaine : 24 %").is_none() && window.query_by_label("Claude, 5 heures : 12 %").is_some());
    click(&mut window, "Connexions");
    frames(&mut window);
    assert_eq!(world.atelier.config()["settings"]["page"], "connections");
    click(&mut window, "Terminal");
    frames(&mut window);
    assert_eq!(world.atelier.terminals().len(), 1);
    world.atelier.shutdown();
}

/// A project is said to be a Roblox game or not on its page; for a game, Rojo starts and stops
/// from there and from under its name in the menu.
#[test]
fn a_roblox_project_offers_rojo_and_the_others_do_not() {
    let _guard = one_at_a_time();
    let world = World::roblox();
    let atelier = &world.atelier;
    let mut window = world.window();
    let kind = "C'est un jeu Roblox";
    let start = "Lancer le serveur Rojo";
    frames(&mut window);
    assert!(window.query_by_label(start).is_some(), "under the project's name");
    click(&mut window, start);
    frames(&mut window);
    assert!(atelier.projects.rojo_ours("Demo"));
    window.state_mut().open_project("Demo");
    wait_for(&mut window, "its page", |w| w.query_by_label("Arrêter Rojo").is_some());
    click(&mut window, "Arrêter Rojo");
    frames(&mut window);
    assert!(!atelier.projects.rojo_ours("Demo"));
    click(&mut window, "Lancer Rojo");
    frames(&mut window);
    assert!(atelier.projects.rojo_ours("Demo"));
    assert!(window.query_by_label("Arrêter le serveur Rojo").is_some(), "the menu says the same");
    // No longer a game: Rojo stops and its buttons go; a game again, with its own command.
    let served = atelier.config()["projects"]["Demo"]["serve"].clone();
    click(&mut window, kind);
    frames(&mut window);
    assert!(!atelier.projects.rojo_ours("Demo") && atelier.config()["projects"]["Demo"]["serve"].is_null());
    assert!(window.query_by_label("Lancer Rojo").is_none() && window.query_by_label(start).is_none());
    click(&mut window, kind);
    frames(&mut window);
    assert_eq!(atelier.config()["projects"]["Demo"]["serve"], served);
    assert!(window.query_by_label("Lancer Rojo").is_some());
    atelier.shutdown();
}

/// A Rojo that stops by itself is said, once, with its last words.
#[test]
fn rojo_stopping_by_itself_is_said() {
    let _guard = one_at_a_time();
    let world = World::new();
    let atelier = &world.atelier;
    let settings = json!({"path": world.repo.to_string_lossy(), "serve": ["cmd.exe", "/c", "echo no project file"]});
    atelier.projects.start_rojo("Demo", &settings).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let said = loop {
        if let Some(said) = atelier.projects.rojo_gone("Demo") { break said; }
        assert!(Instant::now() < until, "never said");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(said, "no project file");
    assert!(atelier.projects.rojo_gone("Demo").is_none() && atelier.projects.rojo_serving().is_none());
    atelier.projects.start_rojo("Demo", &json!({"path": world.repo.to_string_lossy(), "serve": ["cmd.exe", "/c", "ping -n 60 127.0.0.1 >nul"]})).unwrap();
    assert_eq!(atelier.projects.rojo_serving().as_deref(), Some("Demo"));
    atelier.projects.stop_rojo("Demo");
    assert!(atelier.projects.rojo_gone("Demo").is_none(), "asked to stop: nothing to say");
    atelier.shutdown();
}
