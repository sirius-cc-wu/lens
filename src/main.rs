use std::path::PathBuf;

use clap::{
    error::ErrorKind, parser::ValueSource, CommandFactory, FromArgMatches, Parser, Subcommand,
};

#[derive(Debug, Parser)]
#[command(
    about = "Open a Markdown file with PlantUML diagrams in a browser",
    after_help = "Examples:\n  lens\n  lens docs\n  lens review\n  lens stop\n  lens --scope target .hidden/docs    Limit discovery to a visible directory below a hidden parent"
)]
struct Arguments {
    #[arg(value_name = "TARGET")]
    target: Option<PathBuf>,

    #[arg(long, value_enum, default_value_t = lens::TargetScope::Repository)]
    scope: lens::TargetScope,

    #[arg(long = "lens-background-service", hide = true)]
    background_service: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
enum Command {
    /// Open a live review workbench for a Git worktree
    Review {
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,

        #[arg(long, value_name = "REF")]
        base: Option<String>,

        #[command(subcommand)]
        command: Option<ReviewCommand>,
    },
    /// Stop the background Lens service for the current user
    Stop,
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
enum ReviewCommand {
    /// Export published review comments for coding agents
    Export {
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,

        #[arg(long, conflicts_with = "markdown")]
        json: bool,

        #[arg(long, conflicts_with = "json")]
        markdown: bool,

        #[arg(long)]
        include_resolved: bool,
    },
}

fn try_parse_arguments<I, T>(args: I) -> Result<Arguments, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let matches = Arguments::command().try_get_matches_from(args)?;
    let scope_explicit = matches.value_source("scope") == Some(ValueSource::CommandLine);
    let arguments = Arguments::from_arg_matches(&matches)?;
    if arguments.command.is_some() {
        if scope_explicit {
            return Err(Arguments::command().error(
                ErrorKind::ArgumentConflict,
                "the argument '--scope <SCOPE>' cannot be used with a subcommand",
            ));
        }
        if arguments.target.is_some() {
            return Err(Arguments::command().error(
                ErrorKind::ArgumentConflict,
                "a target path cannot be used with a subcommand",
            ));
        }
        if arguments.background_service {
            return Err(Arguments::command().error(
                ErrorKind::ArgumentConflict,
                "the argument '--lens-background-service' cannot be used with a subcommand",
            ));
        }
        if let Some(Command::Review {
            path,
            base,
            command: Some(ReviewCommand::Export { .. }),
        }) = &arguments.command
        {
            if base.is_some() {
                return Err(Arguments::command().error(
                    ErrorKind::ArgumentConflict,
                    "the argument '--base <REF>' cannot be used with 'review export'",
                ));
            }
            if path.is_some() {
                return Err(Arguments::command().error(
                    ErrorKind::ArgumentConflict,
                    "a path before 'export' cannot be used with 'review export'",
                ));
            }
        }
    }
    Ok(arguments)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arguments = try_parse_arguments(std::env::args_os()).unwrap_or_else(|error| error.exit());
    if arguments.background_service {
        lens::run_background_service().await
    } else if let Some(command) = arguments.command {
        match command {
            Command::Review {
                command:
                    Some(ReviewCommand::Export {
                        path,
                        json,
                        include_resolved,
                        ..
                    }),
                ..
            } => {
                let format = if json {
                    lens::ReviewExportFormat::Json
                } else {
                    lens::ReviewExportFormat::Markdown
                };
                lens::review_export(path, format, include_resolved).await
            }
            Command::Review {
                path,
                base,
                command: None,
            } => lens::review(path, base).await,
            Command::Stop => lens::stop().await,
        }
    } else {
        lens::open(arguments.target, arguments.scope).await
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{try_parse_arguments, Command, ReviewCommand};

    #[test]
    fn stop_argument_then_parses_as_stop_command() {
        let parsed = try_parse_arguments(["lens", "stop"]).expect("arguments should parse");

        assert_eq!(parsed.command, Some(Command::Stop));
        assert_eq!(parsed.target, None);
    }

    #[test]
    fn review_command_variants_then_parse_expected_options() {
        let cases: &[(&[&str], Command)] = &[
            (
                &["lens", "review"],
                Command::Review {
                    path: None,
                    base: None,
                    command: None,
                },
            ),
            (
                &["lens", "review", "docs/spec", "--base", "main"],
                Command::Review {
                    path: Some(PathBuf::from("docs/spec")),
                    base: Some("main".to_owned()),
                    command: None,
                },
            ),
            (
                &["lens", "review", "./export"],
                Command::Review {
                    path: Some(PathBuf::from("./export")),
                    base: None,
                    command: None,
                },
            ),
            (
                &["lens", "review", "export"],
                Command::Review {
                    path: None,
                    base: None,
                    command: Some(ReviewCommand::Export {
                        path: None,
                        json: false,
                        markdown: false,
                        include_resolved: false,
                    }),
                },
            ),
            (
                &["lens", "review", "export", "--json"],
                Command::Review {
                    path: None,
                    base: None,
                    command: Some(ReviewCommand::Export {
                        path: None,
                        json: true,
                        markdown: false,
                        include_resolved: false,
                    }),
                },
            ),
            (
                &["lens", "review", "export", "--markdown"],
                Command::Review {
                    path: None,
                    base: None,
                    command: Some(ReviewCommand::Export {
                        path: None,
                        json: false,
                        markdown: true,
                        include_resolved: false,
                    }),
                },
            ),
            (
                &["lens", "review", "export", "/repo", "--json"],
                Command::Review {
                    path: None,
                    base: None,
                    command: Some(ReviewCommand::Export {
                        path: Some(PathBuf::from("/repo")),
                        json: true,
                        markdown: false,
                        include_resolved: false,
                    }),
                },
            ),
            (
                &[
                    "lens",
                    "review",
                    "export",
                    "/repo",
                    "--json",
                    "--include-resolved",
                ],
                Command::Review {
                    path: None,
                    base: None,
                    command: Some(ReviewCommand::Export {
                        path: Some(PathBuf::from("/repo")),
                        json: true,
                        markdown: false,
                        include_resolved: true,
                    }),
                },
            ),
        ];
        for (args, expected) in cases {
            let parsed = try_parse_arguments(args.iter().copied())
                .unwrap_or_else(|e| panic!("args {args:?} failed: {e}"));
            assert_eq!(parsed.command.as_ref(), Some(expected), "args {args:?}");
            assert_eq!(parsed.target, None, "args {args:?}");
        }
    }

    #[test]
    fn review_export_invalid_combinations_then_reject() {
        let cases: &[&[&str]] = &[
            &["lens", "review", "--base", "main", "export"],
            &["lens", "review", "somepath", "export"],
            &["lens", "--scope", "target", "review", "export"],
            &["lens", "review", "export", "--json", "--markdown"],
            &["lens", "review", "export", "--yaml"],
        ];
        for args in cases {
            assert!(
                try_parse_arguments(args.iter().copied()).is_err(),
                "expected error for {args:?}"
            );
        }
    }

    #[test]
    fn dot_slash_review_argument_then_parses_as_literal_target() {
        let parsed = try_parse_arguments(["lens", "./review"]).expect("arguments should parse");

        assert_eq!(parsed.target, Some(PathBuf::from("./review")));
        assert_eq!(parsed.command, None);
    }

    #[test]
    fn scope_flag_with_dot_slash_review_then_parses_as_literal_target() {
        let parsed = try_parse_arguments(["lens", "--scope", "target", "./review"])
            .expect("arguments should parse");

        assert_eq!(parsed.target, Some(PathBuf::from("./review")));
        assert_eq!(parsed.scope, lens::TargetScope::Target);
        assert_eq!(parsed.command, None);
    }

    #[test]
    fn scope_flag_with_review_subcommand_then_rejects_invalid_combination() {
        let error = try_parse_arguments(["lens", "--scope", "target", "review"])
            .expect_err("scope flag with review subcommand should fail");

        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn scope_flag_with_stop_subcommand_then_rejects_invalid_combination() {
        let error = try_parse_arguments(["lens", "--scope", "target", "stop"])
            .expect_err("scope flag with stop subcommand should fail");

        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn target_argument_then_parses_as_target_without_command() {
        let parsed = try_parse_arguments(["lens", "docs/spec.md"]).expect("arguments should parse");

        assert_eq!(parsed.target, Some(PathBuf::from("docs/spec.md")));
        assert_eq!(parsed.command, None);
    }

    #[test]
    fn empty_arguments_then_target_and_command_are_none() {
        let parsed = try_parse_arguments(["lens"]).expect("arguments should parse");

        assert_eq!(parsed.target, None);
        assert_eq!(parsed.command, None);
    }
}
