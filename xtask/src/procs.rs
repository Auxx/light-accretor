//! The processes the calling agent left running (REQ-DEV-007).

use crate::cli::{Command, Ctx, Outcome, Usage};

pub fn command() -> Command {
    Command {
        name: "procs",
        summary: "",
        usage: "",
        run,
    }
}

fn run(_ctx: &Ctx, _args: &[String]) -> Result<Outcome, Usage> {
    todo!()
}
