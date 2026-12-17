//! Running the tests in the Fedora checkout under WSL (REQ-DEV-004).

use crate::cli::{Command, Ctx, Outcome, Usage};

pub fn command() -> Command {
    Command {
        name: "fedora",
        summary: "Run `cargo xtask test` in the Fedora checkout under WSL",
        usage: "usage: cargo xtask fedora [--test <name>]... [<filter>...]\n\
                \n\
                Runs `cargo xtask test` with the same arguments in the Fedora checkout under\n\
                WSL, after fast-forwarding it to this checkout's HEAD. Windows only.\n\
                \n\
                LA_FEDORA_DISTRO    the WSL distribution (default FedoraLinux-45)\n\
                LA_FEDORA_CHECKOUT  the checkout in it (default ~/dev/light-accretor)",
        run,
    }
}

fn run(_ctx: &Ctx, _args: &[String]) -> Result<Outcome, Usage> {
    todo!()
}
