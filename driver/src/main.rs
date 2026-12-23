fn main() -> std::process::ExitCode {
    offhand::cli::run(std::env::args().skip(1).collect())
}
