use std::process::ExitCode;

use tmux_leap::{
    Error, Result,
    tmux::Tmux,
    ui::{self, TerminalGuard, UiOptions},
};

struct Arguments {
    pane_id: String,
}

fn parse_arguments() -> Result<Arguments> {
    let mut pane_id = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--pane" => {
                pane_id = Some(
                    arguments
                        .next()
                        .ok_or_else(|| Error::new("--pane requires a pane ID"))?,
                );
            }
            "-h" | "--help" => {
                println!("Usage: tmux-leap --pane PANE_ID\n       tmux-leap --version");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("tmux-leap {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            _ => return Err(Error::new(format!("unknown argument {argument:?}"))),
        }
    }
    Ok(Arguments {
        pane_id: pane_id.ok_or_else(|| Error::new("--pane is required"))?,
    })
}

fn run() -> Result<()> {
    let arguments = parse_arguments()?;
    let tmux = Tmux::default();
    let snapshot = tmux.snapshot(&arguments.pane_id)?;
    let options = UiOptions::try_from(tmux.options()?)?;
    let selection = {
        let _terminal = TerminalGuard::new()?;
        ui::run(&snapshot.screen, snapshot.cursor, &options, |position| {
            tmux.move_to(&snapshot, position)
        })?
    };
    if let Some(selection) = selection {
        tmux.move_to(&snapshot, selection.position)?;
        if let Some(key) = selection.next_key {
            tmux.send_key(&snapshot.pane_id, key)?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tmux-leap: {error}");
            ExitCode::FAILURE
        }
    }
}
