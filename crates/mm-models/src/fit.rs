//! "Would a model run well on this Mac?": which one to use, what it needs, and about how long a step takes,
//! before anything is downloaded. Estimates from the chip and the memory; the card says so.

use serde::Serialize;

/// Apple chips: memory speed in GB/s, and how many tokens per second a full-size (32 or 40 core) or usual
/// GPU reads with a 7-billion model at 4 bits. From llama.cpp's published Apple Silicon table; the newest
/// chips are set to the one before them, so the estimate is never too rosy.
const CHIPS: &[(&str, f64, f64)] = &[
    ("M1 Ultra", 800.0, 1000.0),
    ("M1 Max", 400.0, 500.0),
    ("M1 Pro", 200.0, 250.0),
    ("M1", 68.0, 115.0),
    ("M2 Ultra", 800.0, 1100.0),
    ("M2 Max", 400.0, 600.0),
    ("M2 Pro", 200.0, 320.0),
    ("M2", 100.0, 175.0),
    ("M3 Ultra", 800.0, 1300.0),
    ("M3 Max", 300.0, 650.0),
    ("M3 Pro", 150.0, 330.0),
    ("M3", 100.0, 180.0),
    ("M4 Max", 410.0, 750.0),
    ("M4 Pro", 273.0, 400.0),
    ("M4", 120.0, 215.0),
    ("M5 Max", 410.0, 750.0),
    ("M5 Pro", 273.0, 400.0),
    ("M5", 120.0, 215.0),
];

/// One model worth running, with what it needs. `active` is how many billion parameters work on each word:
/// far fewer than the whole for the mixture-of-experts one, which is why it answers quickly.
struct Kind {
    model: &'static str,
    name: &'static str,
    what: &'static str,
    disk_gb: f64,
    /// Memory of the Mac it wants, with room left for the apps it works in.
    ram_gb: f64,
    active: f64,
}

const KINDS: &[Kind] = &[
    Kind { model: "qwen3-vl:30b", name: "Qwen3-VL 30B", what: "Follows longer tasks and reads the screen well.", disk_gb: 20.0, ram_gb: 32.0, active: 4.0 },
    Kind { model: "qwen3-vl:8b", name: "Qwen3-VL 8B", what: "Good for short tasks: open, click, fill in, look up.", disk_gb: 6.1, ram_gb: 16.0, active: 8.0 },
    Kind { model: "qwen3-vl:4b", name: "Qwen3-VL 4B", what: "Simple commands only.", disk_gb: 3.3, ram_gb: 8.0, active: 4.0 },
];

/// What a step costs a small local model: new words to read (the screen that changed) and words to write.
const STEP_READ: f64 = 1_400.0;
const STEP_WRITE: f64 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Pleasant to use.
    Good,
    /// Works, with a wait at every step.
    Slow,
    /// Better with a model in the cloud.
    NotForThis,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fit {
    /// "M1 Pro", or the processor's own name.
    pub chip: String,
    pub ram_gb: f64,
    pub verdict: Verdict,
    pub model: String,
    pub name: String,
    pub what: String,
    pub disk_gb: f64,
    pub needs_ram_gb: f64,
    /// Seconds for one step, from and to. None when the chip is not known.
    pub step_secs: Option<(u32, u32)>,
    /// The three facts in one line each, ready to show.
    pub speed: String,
    pub headline: String,
}

/// "Apple M1 Pro" → "M1 Pro".
fn chip(brand: &str) -> &str {
    brand.trim().strip_prefix("Apple ").unwrap_or(brand.trim())
}

pub fn fit(brand: &str, ram_gb: f64) -> Fit {
    let name = chip(brand);
    let k = KINDS.iter().find(|k| ram_gb >= k.ram_gb - 0.5).unwrap_or(&KINDS[KINDS.len() - 1]);
    let secs = CHIPS.iter().find(|(c, ..)| *c == name).map(|(_, memory, reads)| {
        // Reading scales with the parameters at work; writing with how fast the memory hands them over,
        // of which about two thirds is reached in practice.
        let read = STEP_READ / (reads * 7.0 / k.active);
        let write = STEP_WRITE / (memory * 0.65 / (k.active * 0.6));
        read + write
    });
    let verdict = match secs {
        _ if ram_gb < 15.5 => Verdict::NotForThis,
        Some(s) if s <= 4.5 => Verdict::Good,
        Some(s) if s <= 12.0 => Verdict::Slow,
        _ => Verdict::NotForThis,
    };
    let step_secs = secs.map(|s| (s.round().max(1.0) as u32, (s * 1.7).ceil() as u32));
    let speed = match step_secs {
        Some((a, b)) if a == b => format!("About {a} seconds a step"),
        Some((a, b)) => format!("About {a} to {b} seconds a step"),
        None => "Speed not known for this processor".into(),
    };
    let headline = match verdict {
        Verdict::Good => "This Mac can run Marsmelo without the cloud",
        Verdict::Slow => "This Mac can run a model itself, at a slower pace",
        Verdict::NotForThis => "This Mac is better off with a model in the cloud",
    };
    Fit { chip: name.into(), ram_gb, verdict, model: k.model.into(), name: k.name.into(), what: k.what.into(), disk_gb: k.disk_gb, needs_ram_gb: k.ram_gb, step_secs, speed, headline: headline.into() }
}

/// [`fit`] for the computer this runs on.
pub fn this_mac() -> Option<Fit> {
    let out = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "machdep.cpu.brand_string"]).output().ok()?;
    Some(fit(&String::from_utf8_lossy(&out.stdout), crate::local::mac_ram_gb()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mac_gets_the_model_it_can_carry() {
        let f = |c: &str, r: f64| fit(&format!("Apple {c}\n"), r);
        let pro = f("M1 Pro", 16.0);
        assert_eq!((pro.model.as_str(), pro.verdict, pro.chip.as_str()), ("qwen3-vl:8b", Verdict::Slow, "M1 Pro"));
        assert_eq!(pro.speed, "About 9 to 15 seconds a step");
        let max = f("M4 Max", 64.0);
        assert_eq!((max.model.as_str(), max.verdict), ("qwen3-vl:30b", Verdict::Good));
        assert_eq!(f("M2", 8.0).verdict, Verdict::NotForThis);
        assert_eq!(f("M1", 16.0).verdict, Verdict::NotForThis, "enough memory, too slow a chip");
        // Not in the list: no numbers are made up.
        let new = f("M9 Pro", 64.0);
        assert_eq!((new.step_secs, new.verdict), (None, Verdict::NotForThis));
    }

    #[test]
    fn a_faster_chip_is_never_slower() {
        let s = |c: &str| fit(&format!("Apple {c}"), 32.0).step_secs.unwrap().0;
        assert!(s("M1 Max") <= s("M1 Pro") && s("M1 Pro") <= s("M1"));
        assert!(s("M4 Max") <= s("M4 Pro") && s("M4 Pro") <= s("M4"));
    }
}
