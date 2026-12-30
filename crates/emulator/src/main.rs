mod canvas;
mod control;
mod platform;

use crate::platform::EmulatorPlatform;
use plato_app::app::{run, ExitStatus};
use plato_core::anyhow::{Context as ResultExt, Error};
use std::env;
use std::os::unix::process::CommandExt;
use std::process::Command;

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
