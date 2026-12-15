//! x86sim ctl arkit: `x86sim arkit on | off`, the device feature "arkit" (features-def.json; off by default: no ARKit
//! tracking, as in Apple's simulator), from the device's next start. With it on, libsimshim's simshim_arkit.c runs
//! world tracking in third-party apps, the camera turned by the device's motion (`x86sim motion`).
use anyhow::{bail, Result};
use x86sim_core::{exit, features, simctl::Dev};

pub fn main(a: Vec<String>) -> Result<i32> {
    let dev = Dev::configured();
    let Some(w @ ("on" | "off")) = a.first().map(String::as_str) else { bail!(exit::fail(2, "x86sim arkit on | off")) };
    if features::load(&dev.dir).enabled("arkit") != (w == "on") {
        features::set(&dev.dir, "arkit", w == "on")?;
        println!("ARKit is now {w} for this phone, from its next start (x86sim restart)");
    }
    Ok(0)
}
