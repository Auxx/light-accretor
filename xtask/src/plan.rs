//! Keeping a plan in step with its roadmap and its tests (REQ-DEV-006).

use crate::cli::{Command, Ctx, Outcome, Usage};

pub fn command() -> Command {
    Command {
        name: "plan",
        summary: "",
        usage: "",
        run,
    }
}

fn run(_ctx: &Ctx, _args: &[String]) -> Result<Outcome, Usage> {
    todo!()
}
