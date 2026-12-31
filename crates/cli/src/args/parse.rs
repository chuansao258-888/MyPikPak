/// What the arguments ask for.
pub(crate) enum Command {
    Help,
    Version,
}

/// `None`: the arguments make no sense.
pub(crate) fn parse(args: &[String]) -> Option<Command> {
    match args {
        [flag] if flag == "--help" => Some(Command::Help),
        [flag] if flag == "--version" => Some(Command::Version),
        _ => None,
    }
}
