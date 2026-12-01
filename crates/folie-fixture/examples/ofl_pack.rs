//! Fabrique l'archive OFL de Folie (voir `scripts/ofl-sync.sh`) :
//! `ofl_pack <dossier fixtures/ ou zip> <archive.zip> <rapport.md> <source> <date>`.

use std::path::Path;
use std::process::ExitCode;

use folie_fixture::archive;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, report_path, source, date] = &args[..] else {
        eprintln!("usage : ofl_pack <dossier fixtures/ ou zip> <archive.zip> <rapport.md> <source> <date>");
        return ExitCode::FAILURE;
    };
    let input = Path::new(input);
    let packed = if input.is_dir() {
        archive::pack_dir(input, source, date)
    } else {
        std::fs::read(input).map_err(|e| e.to_string()).and_then(|bytes| archive::pack_zip(&bytes, source, date))
    };
    let (bytes, report) = match packed {
        Ok(packed) => packed,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::write(output, &bytes).and_then(|_| std::fs::write(report_path, report.markdown())) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    println!(
        "{} fiches retenues ({} avec des modes écartés), {} écartées, {} redirections ; {} Ko",
        report.included,
        report.partial.len(),
        report.failed.len(),
        report.redirects.len(),
        bytes.len() / 1024
    );
    ExitCode::SUCCESS
}
