use clap::{Args, Subcommand};

use crate::cmd::CameraArgs;
use crate::output::format;
use crate::vapix::aoa;

#[derive(Args)]
pub struct AoaCmd {
    #[command(subcommand)]
    pub command: AoaCommands,
}

#[derive(Subcommand)]
pub enum AoaCommands {
    /// List AXIS Object Analytics scenarios: id, name, type, object classes, filters and areas
    List(CameraArgs),
    /// Show the full Object Analytics configuration (for backup, or to diff two cameras)
    Show(CameraArgs),
}

impl AoaCmd {
    pub fn run(self) -> anyhow::Result<()> {
        match self.command {
            AoaCommands::List(args) => {
                let config = aoa::get_configuration(&args.client()?)?;
                format::ok(&aoa::list_scenarios(&config));
                Ok(())
            }
            AoaCommands::Show(args) => {
                format::ok(&aoa::get_configuration(&args.client()?)?);
                Ok(())
            }
        }
    }
}
