mod kobo;

use crate::kobo::Kobo;
use plato_app::app::{run, ExitStatus};
use plato_core::anyhow::{format_err, Context as ResultExt, Error};
use std::fs::File;

fn main() -> Result<(), Error> {
    // The model can't be guessed, and a wrong one drives the screen with the wrong driver.
    if std::env::var_os("PRODUCT").is_none() {
        return Err(format_err!(
            "unsupported Kobo (PRODUCT is not set): reader-kobo only runs on the Libra H₂O, \
             the Libra Colour and the Sage"
        ));
    }

    match run(&mut Kobo)? {
        ExitStatus::Share => {
            File::create("/tmp/plato_usb_share").context("can't request USB sharing")?;
        }
        ExitStatus::Restart => {
            File::create("/tmp/plato_restart").context("can't request Plato restart")?;
        }
        ExitStatus::Reboot => {
            File::create("/tmp/reboot").ok();
        }
        ExitStatus::PowerOff => {
            File::create("/tmp/power_off").ok();
        }
        _ => (),
    }

    Ok(())
}
