//! The IDs the documents define and cite (REQ-DEV-005).

use crate::cli::{Command, Ctx, Outcome, Usage};

pub fn command() -> Command {
    Command {
        name: "doc-ids",
        summary: "",
        usage: "",
        run,
    }
}

fn run(_ctx: &Ctx, _args: &[String]) -> Result<Outcome, Usage> {
    todo!()
}
