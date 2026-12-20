fn main() {
    let code = match std::env::args().nth(1).as_deref() {
        Some("--smoke") => match karui_host::launch::smoke() {
            Ok(code) => code,
            Err(e) => {
                eprintln!("karui: {e:#}");
                1
            }
        },
        _ => {
            eprintln!("usage: karui --smoke");
            2
        }
    };
    std::process::exit(code);
}
