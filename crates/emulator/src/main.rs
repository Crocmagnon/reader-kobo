mod canvas;
mod control;
mod platform;

use std::env;
use std::process::Command;
use std::os::unix::process::CommandExt;
use plato_core::anyhow::{Error, Context as ResultExt};
use plato_app::app::{run, ExitStatus};
use crate::platform::EmulatorPlatform;

fn main() -> Result<(), Error> {
    let mut platform = EmulatorPlatform::new();

    if run(&mut platform)? == ExitStatus::Restart {
        // The window goes before the new process opens its own.
        drop(platform);
        let error = Command::new(env::current_exe()?)
                            .args(env::args_os().skip(1))
                            .exec();
        return Err(error).context("can't restart Plato emulator");
    }

    Ok(())
}
