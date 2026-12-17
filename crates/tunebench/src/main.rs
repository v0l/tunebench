fn main() -> std::process::ExitCode {
    tunebench::run_cli(std::env::args().skip(1).collect())
}
