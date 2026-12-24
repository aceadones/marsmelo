//! Parsing and planning must be effectively free: well under 5 ms per request,
//! even in a debug build, and even for requests that turn out not to be instant.

use mm_instant::apps::sample_apps;
use mm_instant::{Ctx, parse};
use std::time::Instant;

#[test]
fn parse_and_plan_take_under_five_milliseconds() {
    let apps = sample_apps();
    let ctx = Ctx { apps: &apps, last: None };
    let requests = [
        "open spotify",
        "hey marsmelo, could you please open Visual Studio Code for me",
        "new tab",
        "scroll down a little",
        "go to youtube.com",
        "open Safari and go to youtube.com",
        "set volume to 40%",
        "type hello world and press enter",
        "press command shift t",
        "minimze",
        "open the email from Sam and reply to the question about the budget for next quarter",
        "write a long email to my landlord about the broken heater and ask when it can be fixed",
    ];
    // The table is built once, on first use.
    for r in requests {
        let _ = parse(r, &ctx);
    }
    let mut worst = std::time::Duration::ZERO;
    let start = Instant::now();
    let rounds = 20;
    for _ in 0..rounds {
        for r in requests {
            // The quicker of two, so a pause of the machine is not taken for a slow request.
            let once = || {
                let t = Instant::now();
                let _ = parse(r, &ctx);
                t.elapsed()
            };
            worst = worst.max(once().min(once()));
        }
    }
    let avg = start.elapsed() / (2 * rounds * requests.len() as u32);
    eprintln!("average {avg:?}, worst {worst:?}");
    assert!(worst.as_micros() < 5000, "slowest request took {worst:?}");
    assert!(avg.as_micros() < 2000, "average {avg:?}");
}

#[test]
fn building_the_table_is_cheap_too() {
    let t = Instant::now();
    let table = mm_instant::table::table();
    assert!(table.phrase_count() > 800, "{}", table.phrase_count());
    assert!(t.elapsed().as_millis() < 100, "{:?}", t.elapsed());
}
