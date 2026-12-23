fn main() {
    if sesame_lattice::protect_helper().is_err() {
        std::process::exit(1)
    }
    sesame_lattice::browser_host::run();
}
