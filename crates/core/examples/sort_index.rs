//! Writes a dictionary's index sorted, so that Plato searches it on disk without loading it.

use std::fs::File;
use std::io::BufWriter;

use anyhow::{Context, Error};

fn main() -> Result<(), Error> {
    let mut args = std::env::args_os().skip(1);
    let (Some(input), Some(output), None) = (args.next(), args.next(), args.next()) else {
        anyhow::bail!("usage: sort_index <index> <sorted index>");
    };
    let mut output = BufWriter::new(File::create(output).context("can't create the output")?);
    plato_core::dictionary::sort_index(input, &mut output)?;
    Ok(())
}
