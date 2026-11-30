// (only so that the crate builds on a desktop too; an iPhone or an iPad
// starts at the library's `run`, Tauri's mobile entry point)
fn main() {
    panda_ios::run();
}
