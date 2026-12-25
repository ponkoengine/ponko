//! `ponko open-report`: starts the game where a player's problem report was
//! made. The engine reads the report (`ponko::problem_reports`).

use std::path::Path;

use crate::run;

pub(crate) const USAGE: &str = "\
ponko open-report: start the game at the moment a problem report was made

Usage: ponko open-report <report.zip> [<project>] [options of `ponko run`]

Builds the game in <project> (or the folder you are in) and starts it with the
world of the report. What the player wrote is printed at the start. The report
may come from anyone: only its world is used, and names in it that lead out of
the game's files are dropped. Your own saves stay as they are; the game keeps
its files in a temporary folder this time.

Guide: https://ponko.dev/guide/problem-reports.html";

pub(crate) fn open(args: &[String], cwd: &Path) -> Result<String, String> {
    let before = args.iter().take_while(|a| *a != "--");
    if before.clone().any(|a| a == "-h" || a == "--help") {
        return Ok(USAGE.to_string());
    }
    if let Some(option) = args.first().filter(|a| a.starts_with('-')) {
        return Err(format!("first the report, then {option}\n\n{USAGE}"));
    }
    let Some((report, rest)) = args.split_first() else {
        return Err(format!("which report?\n\n{USAGE}"));
    };
    if let Some(no) = before.clone().find(|a| *a == "--hot" || *a == "--release") {
        return Err(format!("a report opens in a plain debug build: leave {no} out"));
    }
    let report = cwd.join(report);
    if !report.is_file() {
        return Err(format!("there is no file {}", report.display()));
    }
    let data = std::env::temp_dir().join("ponko-open-report");
    run::start_game(
        rest,
        cwd,
        &[("PONKO_OPEN_REPORT", report.into()), ("PONKO_DATA_DIR", data.into())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_has_to_be_there() {
        let open = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(ToString::to_string).collect();
            open(&args, Path::new("/nowhere"))
        };
        assert!(open(&[]).unwrap_err().starts_with("which report?"));
        assert!(open(&["a.zip"]).unwrap_err().contains("there is no file"));
        assert!(open(&["a.zip", "--release"]).unwrap_err().contains("--release"));
        assert_eq!(open(&["--help"]).unwrap(), USAGE);
    }
}
