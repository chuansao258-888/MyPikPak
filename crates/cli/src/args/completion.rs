//! `completion powershell`: the script is made from the list of commands.

use super::commands::{COMMANDS, GLOBAL_FLAGS};

fn quoted<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let words: Vec<String> = words.map(|word| format!("'{word}'")).collect();
    format!("@({})", words.join(", "))
}

const START: &str =
    "Register-ArgumentCompleter -Native -CommandName mypikpak, mypikpak.exe -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)
    $commands = @{
";

const END: &str = "    $words = @($commandAst.CommandElements | Select-Object -Skip 1 | ForEach-Object { $_.ToString() } |
        Where-Object { $_ -notlike '-*' })
    if ($wordToComplete -and $words.Count -gt 0 -and $words[-1] -eq $wordToComplete) {
        $words = @($words | Select-Object -SkipLast 1)
    }
    $typed = $words -join ' '
    $found = $commands.Keys | Where-Object { $typed -eq $_ -or $typed.StartsWith(\"$_ \") } |
        Select-Object -First 1
    if ($found) {
        $candidates = $commands[$found] + $options
    } else {
        $candidates = $commands.Keys | Where-Object { $typed -eq '' -or $_.StartsWith(\"$typed \") } |
            ForEach-Object { ($_ -split ' ')[$words.Count] } | Sort-Object -Unique
    }
    $candidates | Where-Object { $_ -like \"$wordToComplete*\" } | ForEach-Object {
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
    }
}
";

pub(crate) fn powershell() -> String {
    let mut script = START.to_owned();
    for spec in COMMANDS {
        let flags = quoted(spec.flags.iter().map(|flag| flag.name));
        script.push_str(&format!("        '{}' = {flags}\n", spec.name));
    }
    let options = quoted(GLOBAL_FLAGS.iter().map(|flag| flag.name));
    script.push_str(&format!("    }}\n    $options = {options}\n"));
    script.push_str(END);
    script
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_completion_script_knows_every_command_and_flag() {
        let script = powershell();
        for spec in COMMANDS {
            assert!(script.contains(&format!("'{}' = @(", spec.name)));
            for flag in spec.flags {
                assert!(script.contains(&format!("'{}'", flag.name)));
            }
        }
        assert!(script.contains("$options = @('--json', '--timeout'"));
    }
}
