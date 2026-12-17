//! Running the tests in the Fedora checkout under WSL (REQ-DEV-004).

use crate::cli::{Command, Ctx, Outcome, Usage};

pub fn command() -> Command {
    Command {
        name: "fedora",
        summary: "",
        usage: "",
        run,
    }
}

fn run(_ctx: &Ctx, _args: &[String]) -> Result<Outcome, Usage> {
    todo!()
}
