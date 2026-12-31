//! The command line: what there is, and the help and the errors in the language
//! of the program. Clap has its own words only in English.

use std::ffi::OsString;

use clap::builder::Styles;
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Command, CommandFactory, FromArgMatches, Parser, Subcommand};
use ledgedeck::fl;

#[derive(Debug, Parser)]
#[command(version, about = fl!("cli-about"))]
pub struct Cli {
    #[command(subcommand)]
    pub task: Option<Task>,
}

#[derive(Debug, Subcommand)]
pub enum Task {
    #[command(about = fl!("cli-toggle"))]
    Toggle,
    #[command(about = fl!("cli-settings"))]
    Settings,
    #[command(subcommand, about = fl!("cli-setup"))]
    Setup(Setup),
    #[command(subcommand, about = fl!("cli-ha"))]
    Ha(Ha),
}

#[derive(Debug, Subcommand)]
pub enum Setup {
    #[command(about = fl!("cli-setup-discord"))]
    Discord,
    #[command(about = fl!("cli-setup-home-assistant"))]
    HomeAssistant,
}

#[derive(Debug, Subcommand)]
pub enum Ha {
    #[command(about = fl!("cli-ha-list"))]
    List,
}

/// Reads the command line. Ends the program after the help and after a mistake,
/// with the same status as clap.
pub fn parse() -> Cli {
    read(std::env::args_os()).unwrap_or_else(|error| match error.kind() {
        ErrorKind::DisplayHelp
        | ErrorKind::DisplayVersion
        | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => error.exit(),
        _ => {
            eprintln!("{}", explain(&error));
            std::process::exit(error.exit_code())
        }
    })
}

fn read(arguments: impl IntoIterator<Item = OsString>) -> Result<Cli, clap::Error> {
    let matches = command().try_get_matches_from(arguments)?;
    Cli::from_arg_matches(&matches)
}

fn command() -> Command {
    let mut command = Cli::command();
    // Clap adds its own options and `help` only now.
    command.build();
    translated(command)
}

fn translated(command: Command) -> Command {
    let styles = Styles::styled();
    let heading = styles.get_usage();
    let template = format!(
        "{{about-with-newline}}\n{heading}{}{heading:#} {{usage}}\n\n{{all-args}}",
        fl!("cli-usage")
    );
    command
        .help_template(template)
        .subcommand_help_heading(fl!("cli-commands"))
        .subcommand_value_name(fl!("cli-command-name"))
        .mut_args(|argument| {
            let argument = match argument.get_id().as_str() {
                "help" => argument.help(fl!("cli-help-option")),
                "version" => argument.help(fl!("cli-version-option")),
                _ => argument,
            };
            argument.help_heading(fl!("cli-options"))
        })
        .mut_subcommands(|command| {
            let command = translated(command);
            if command.get_name() == "help" {
                command.about(fl!("cli-help-command"))
            } else {
                command
            }
        })
}

/// What is wrong, and what would be right.
fn explain(error: &clap::Error) -> String {
    let context = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => Some(text.clone()),
        Some(ContextValue::Strings(texts)) => texts.first().cloned(),
        _ => None,
    };
    let argument = context(ContextKind::InvalidArg);
    let value = context(ContextKind::InvalidValue);
    let reason = match (error.kind(), argument, value) {
        (ErrorKind::InvalidSubcommand, ..) => {
            let command = context(ContextKind::InvalidSubcommand).unwrap_or_default();
            fl!("cli-error-unknown-command", command = command)
        }
        (ErrorKind::UnknownArgument, Some(argument), _) => {
            fl!("cli-error-unknown-argument", argument = argument)
        }
        (ErrorKind::TooManyValues, Some(option), Some(value)) => {
            fl!("cli-error-extra-value", option = option, value = value)
        }
        _ => fl!("cli-error-other"),
    };
    let mut lines = vec![fl!("error", reason = reason)];
    let similar = context(ContextKind::SuggestedSubcommand);
    if let Some(suggestion) = similar.or_else(|| context(ContextKind::SuggestedArg)) {
        lines.push(fl!("cli-error-similar", suggestion = suggestion));
    }
    if let Some(ContextValue::StyledStr(usage)) = error.get(ContextKind::Usage) {
        let usage = usage.to_string();
        let usage = usage.strip_prefix("Usage:").unwrap_or(&usage).trim();
        lines.push(format!("{} {usage}", fl!("cli-usage")));
    }
    lines.push(fl!("cli-error-help"));
    lines.join("\n\n")
}

#[cfg(test)]
mod tests {
    use clap::Arg;

    use super::*;

    #[test]
    fn only_the_options_of_clap_get_another_help() {
        let own = Arg::new("own").long("own").help("Its own help");
        let mut command = Command::new("x").version("1").arg(own);
        command.build();
        let help = translated(command).render_help().to_string();
        for line in ["Its own help", "Show this help", "Show the version"] {
            assert_eq!(help.matches(line).count(), 1, "{line}: {help}");
        }
    }
}
