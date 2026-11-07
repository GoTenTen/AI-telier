//! Puts the logo inside the program, where Windows looks for it.

fn main() {
    println!("cargo:rerun-if-changed=assets/Ai-telier.ico");
    winresource::WindowsResource::new().set_icon("assets/Ai-telier.ico").compile().expect("the logo goes into the program");
}
