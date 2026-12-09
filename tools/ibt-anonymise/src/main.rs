//! `ibt-anonymise <in.ibt> <out.ibt>`: strips driver names and customer IDs
//! from an `.ibt` file's session YAML before it is committed as a fixture.
//! Prints counts only, never a name or an ID (NFR-24).

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: ibt-anonymise <in.ibt> <out.ibt>";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(Path::new(input), Path::new(output)) {
        Ok(report) => {
            println!("anonymised: {report}");
            if report.leftovers > 0 {
                ExitCode::from(3)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(err) => {
            eprintln!("ibt-anonymise: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(input: &Path, output: &Path) -> Result<ibt_anonymise::Report, String> {
    let bytes = std::fs::read(input).map_err(|err| format!("cannot read the input: {err}"))?;
    let (anonymised, report) =
        ibt_anonymise::anonymise_ibt(&bytes).map_err(|err| err.to_string())?;
    std::fs::write(output, anonymised).map_err(|err| format!("cannot write the output: {err}"))?;
    Ok(report)
}
