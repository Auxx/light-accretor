//! Running tests with a summary, and checking red (REQ-DEV-002, REQ-DEV-003).

use crate::cli::{Command, Ctx, Outcome, Usage};

pub fn command() -> Command {
    Command {
        name: "test",
        summary: "",
        usage: "",
        run,
    }
}

fn run(_ctx: &Ctx, _args: &[String]) -> Result<Outcome, Usage> {
    todo!()
}
