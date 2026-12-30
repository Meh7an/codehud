//! `codehud login [on|off|status]`: CodeHUD as a login item through SMAppService, which works
//! only from inside an app bundle such as the development bundle. The Settings switch comes with
//! M5.7; nothing turns it on by itself.

use std::{ffi::OsString, process::ExitCode};

use anyhow::{Context, bail};
use objc2_foundation::NSBundle;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

/// Runs the command.
///
/// # Errors
/// Fails outside an app bundle, on an unknown word, or when macOS refuses the change.
pub fn run(args: &[OsString]) -> anyhow::Result<ExitCode> {
    let word = args
        .first()
        .and_then(|word| word.to_str())
        .unwrap_or("status");
    let bundle = NSBundle::mainBundle()
        .bundleIdentifier()
        .context("codehud login works only from inside an app bundle")?;
    // SAFETY: the main app's own login item service, available on macOS 13 and later.
    let service = unsafe { SMAppService::mainAppService() };
    match word {
        "status" => {}
        // SAFETY: registers the bundle that runs this code as its own login item.
        "on" => unsafe { service.registerAndReturnError() }
            .map_err(|error| anyhow::anyhow!("{}", error.localizedDescription()))?,
        // SAFETY: removes the login item `on` registered.
        "off" => unsafe { service.unregisterAndReturnError() }
            .map_err(|error| anyhow::anyhow!("{}", error.localizedDescription()))?,
        other => bail!("codehud login takes on, off or status, not {other}"),
    }
    // SAFETY: reads the service's current status.
    let status = unsafe { service.status() };
    println!("{bundle}: {}", describe(status));
    Ok(ExitCode::SUCCESS)
}

fn describe(status: SMAppServiceStatus) -> &'static str {
    match status {
        SMAppServiceStatus::Enabled => "starts at login",
        SMAppServiceStatus::RequiresApproval => {
            "waits for approval in System Settings > General > Login Items"
        }
        SMAppServiceStatus::NotRegistered => "does not start at login",
        SMAppServiceStatus::NotFound => "not found by macOS",
        _ => "in an unknown state",
    }
}
