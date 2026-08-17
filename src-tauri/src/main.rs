fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    if arguments.iter().any(|argument| argument == "--pty-daemon") {
        if let Err(error) = orquestrador_ia_lib::daemon::run_default() {
            eprintln!("PTY daemon failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments
        .iter()
        .any(|argument| argument == "--pty-daemon-ping")
    {
        match orquestrador_ia_lib::daemon::ping_default() {
            Ok(response) => println!("{response}"),
            Err(error) => {
                eprintln!("PTY daemon ping failed: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if arguments
        .iter()
        .any(|argument| argument == "--pty-daemon-shutdown")
    {
        match orquestrador_ia_lib::daemon::shutdown_default(true) {
            Ok(response) => println!("{response}"),
            Err(error) => {
                eprintln!("PTY daemon shutdown failed: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    orquestrador_ia_lib::run();
}
