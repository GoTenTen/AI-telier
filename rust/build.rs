//! Puts the logo inside the program, where Windows looks for it, and the commit it is
//! built from, for the update to know what this program has.

fn git(args: &[&str]) -> Option<String> {
    let done = std::process::Command::new("git").args(args).output().ok().filter(|done| done.status.success())?;
    Some(String::from_utf8_lossy(&done.stdout).trim().to_owned())
}

fn main() {
    println!("cargo:rustc-env=ATELIER_COMMIT={}", git(&["rev-parse", "HEAD"]).unwrap_or_default());
    // Written each time HEAD moves, by a commit, a merge or a switch.
    if let Some(moves) = git(&["rev-parse", "--git-path", "logs/HEAD"]).filter(|path| std::path::Path::new(path).is_file()) {
        println!("cargo:rerun-if-changed={moves}");
    }
    println!("cargo:rerun-if-changed=assets/Ai-telier.ico");
    winresource::WindowsResource::new().set_icon("assets/Ai-telier.ico").compile().expect("the logo goes into the program");
}
