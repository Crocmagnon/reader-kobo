mod kobo;

use std::fs::File;
use plato_core::anyhow::{Error, Context as ResultExt};
use plato_app::app::{run, ExitStatus};
use crate::kobo::Kobo;

fn main() -> Result<(), Error> {
    match run(&mut Kobo)? {
        ExitStatus::Share => {
            File::create("/tmp/plato_usb_share").context("can't request USB sharing")?;
        },
        ExitStatus::Restart => {
            File::create("/tmp/plato_restart").context("can't request Plato restart")?;
        },
        ExitStatus::Reboot => {
            File::create("/tmp/reboot").ok();
        },
        ExitStatus::PowerOff => {
            File::create("/tmp/power_off").ok();
        },
        _ => (),
    }

    Ok(())
}
