//! `cargo run -p benchmark -- <cmd>`: what `.github/workflows/benchmark.yml`
//! measures beyond criterion, and the reports it writes. criterion times the
//! checkpoints and keeps its estimates in `target/criterion`; the workflow
//! leaves the rest in the working directory, one file per side (main, the
//! PR):
//!
//! - criterion's output, whose `checkpoint <name> peak heap` lines the bench
//!   prints ([`PR_LOG`], [`MAIN_LOG`]);
//! - `fire build`'s image, timed by `image` ([`PR_IMAGE`], [`MAIN_IMAGE`]);
//! - `fire verify -o`'s report ([`PR_VERIFY`], [`MAIN_VERIFY`]).
//!
//! `comment` sets the two sides against each other for the PR; `record`
//! writes main's figures as its METRICS.md row.

mod comment;
mod criterion;
mod image;
mod record;
mod sloc;
mod verify;

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;

const PR_LOG: &str = "bench_output.txt";
const MAIN_LOG: &str = "bench_main.txt";
const PR_IMAGE: &str = "bench_image.json";
const MAIN_IMAGE: &str = "bench_image_main.json";
const PR_VERIFY: &str = "bench_verify.txt";
const MAIN_VERIFY: &str = "bench_verify_main.txt";
/// The demo every checkpoint, the image and the verification run on.
const DEMO: &str = "datadiode";

#[derive(Parser)]
enum Cmd {
    /// Time `fire build demo/<DEMO>` and write its image report to `out`.
    Image { out: PathBuf },
    /// Print `src/`'s SLOC.
    Sloc,
    /// Print the PR's benchmark comment, in markdown.
    Comment {
        #[arg(long)]
        main_sloc: Option<usize>,
        #[arg(long, default_value = "")]
        run_url: String,
    },
    /// Write this version's row to METRICS.md, and print the version.
    Record {
        #[arg(long)]
        build_secs: u64,
        /// Today, `YYYY-MM-DD`.
        #[arg(long)]
        date: String,
    },
}

fn main() -> Result<()> {
    match Cmd::parse() {
        Cmd::Image { out } => image::measure(&out),
        Cmd::Sloc => {
            println!("{}", sloc::count(&["src"])?);
            Ok(())
        }
        Cmd::Comment { main_sloc, run_url } => {
            print!("{}", comment::render(main_sloc, &run_url)?);
            Ok(())
        }
        Cmd::Record { build_secs, date } => record::write(build_secs, &date),
    }
}
