use clap::Parser;
use std::io::Write;

fn main() {
    install_panic_hint();
    let cli = ripseek::Cli::parse();
    match ripseek::execute(cli) {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(message) => {
            eprintln!("{message}");
            eprintln!("{}", ripseek::report::REPORT_ERROR_HINT);
            std::process::exit(2);
        }
    }
}

fn install_panic_hint() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        default_hook(panic);
        let _ = writeln!(
            std::io::stderr().lock(),
            "{}",
            ripseek::report::REPORT_ERROR_HINT
        );
    }));
}
