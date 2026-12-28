mod kobo;
#[cfg(any(feature = "layout-profiling", feature = "prefetch-profiling"))]
mod layout_profile;

use std::env;
use std::fs::File;
use plato_core::anyhow::{Error, Context as ResultExt};
use plato_app::app::{run, ExitStatus};
use crate::kobo::Kobo;

fn main() -> Result<(), Error> {
    #[cfg(any(feature = "layout-profiling", feature = "prefetch-profiling"))]
    layout_profile::install();
    #[cfg(all(target_arch = "arm", target_env = "musl"))]
    {
        if std::env::var_os("PLATO_VOYAGE_SESSION").as_deref() != Some(std::ffi::OsStr::new("1")) {
            plato_core::anyhow::bail!("launch Plato through its KUAL extension");
        }
        let profile = plato_core::device::kindle::current()?;
        if plato_app::screen_command(profile)? {
            return Ok(());
        }
    }

    match run(&mut Kobo)? {
        ExitStatus::VoyageUsb { reenter } => {
            let path = env::var_os("PLATO_VOYAGE_USB_REQUEST")
                .context("Voyage launcher cannot request USB storage")?;
            std::fs::write(path, if reenter { "reenter" } else { "connect" })
                .context("requesting stock USB storage")?;
        },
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
