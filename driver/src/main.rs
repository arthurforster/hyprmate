fn main() -> std::process::ExitCode {
    hyprmate::cli::run(std::env::args().skip(1).collect())
}
