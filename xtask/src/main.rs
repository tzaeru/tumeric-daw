mod package;

fn main() -> nih_plug_xtask::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((command, rest)) if command == "package" => package::run(rest),
        _ => nih_plug_xtask::main(),
    }
}
