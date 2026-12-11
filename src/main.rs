fn main() {
    // Windows gives the main thread a 1 MB stack, against 8 MB on macOS and Linux. A debug build
    // overflowed it in `init`, so run the program on a thread with the same 8 MB everywhere.
    let worker = std::thread::Builder::new()
        .name("darkroom".into())
        .stack_size(8 << 20)
        .spawn(darkroom::cli::run_cli)
        .expect("failed to start the main thread");
    let code = worker.join().unwrap_or(101);
    std::process::exit(code);
}
