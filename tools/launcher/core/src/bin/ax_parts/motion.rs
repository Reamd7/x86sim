//! x86sim motion: what CoreMotion's sensors read in the device's apps (x86sim_core::motion, host/simmotion).
use crate::x86sim_parts::args::{flag, need};
use anyhow::{bail, Result};
use x86sim_core::{features, instance::Instance, motion};

pub const USAGE: &str = "  motion set [faceup|facedown|portrait|upsidedown|landscapeleft|landscaperight] [--attitude ROLL,PITCH,YAW]
             [--quaternion X,Y,Z,W] [--gravity X,Y,Z] [--user-acceleration X,Y,Z] [--rotation-rate X,Y,Z]
             [--magnetic-field X,Y,Z]
  motion play FILE.csv|FILE.json [--rate R] [--loop] [--wait]
  motion stop | status";

/// Motion is the device feature "motion" (features-def.json; off: no sensors, as in Apple's simulator). Turning it on
/// takes effect at the device's next start.
fn enable(inst: &Instance) -> Result<()> {
    if !features::load(&inst.dir).enabled("motion") {
        features::set(&inst.dir, "motion", true)?;
        println!("{}: motion is now on for this phone, from its next start (x86sim restart)", inst.name);
    }
    Ok(())
}

pub fn run(inst: &Instance, mut args: Vec<String>) -> Result<()> {
    let sub = if args.is_empty() { "status".to_string() } else { args.remove(0) };
    match sub.as_str() {
        "set" => {
            let s = motion::set_args(&args)?.sample()?;
            motion::set(&inst.dir, &s)?;
            println!("{}: {}", inst.name, s.describe());
            enable(inst)?;
        }
        "play" => {
            let looped = flag(&mut args, "--loop");
            let wait = flag(&mut args, "--wait");
            let rate = need(&mut args, "--rate")?.map(|r| r.parse::<f64>()).transpose()?.unwrap_or(1.0);
            let [file] = args.as_slice() else { bail!("motion play FILE.csv|FILE.json [--rate R] [--loop] [--wait]") };
            let rec = motion::parse_file(std::path::Path::new(file))?;
            let st = motion::play(&inst.dir, &rec, rate, looped)?;
            let dur = st["duration"].as_f64().unwrap_or(0.0);
            println!("{}: playing {} samples over {dur:.2} s at {rate}x{}", inst.name, rec.len(), if looped { ", looped" } else { "" });
            enable(inst)?;
            if wait && !looped {
                std::thread::sleep(std::time::Duration::from_secs_f64(dur / rate));
                println!("{}: done (apps read the last attitude, at rest, until motion set / play / stop)", inst.name);
            }
        }
        "stop" => {
            motion::stop(&inst.dir)?;
            println!("{}: no motion source: apps read lying face up, still", inst.name);
        }
        "status" if !features::load(&inst.dir).enabled("motion") => println!("{}: the phone's motion feature is off: apps have no sensors (set or play turns it on)", inst.name),
        "status" => println!("{}", motion::status(&inst.dir)?),
        x => bail!("motion {x}: set, play, stop, status\n{USAGE}"),
    }
    Ok(())
}
