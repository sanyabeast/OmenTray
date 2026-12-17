//! Opens the window without elevation or hardware; feed it `link` messages on stdin.
fn main() {
    omentray::window::run().unwrap();
}
