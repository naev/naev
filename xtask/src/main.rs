use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

mod archive;
mod bioship;
mod data;
mod dist;
mod docs;
mod generated;
mod i18n;
mod install;
#[path = "../../extras/metadata.rs"]
mod metadata;
mod notices;
mod package;
mod progress;
mod rule;
mod run;
mod version;

#[derive(Parser)]
#[command(about, long_about = None)]
struct Cli {
   #[command(subcommand)]
   command: Command,

   /// The generated data tree, defaulting to dat/ under cargo's target directory.
   #[arg(long = "generated-dir", global = true)]
   data_dir: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
   /// Generate the derived data files that ship alongside dat/.
   Data,
   /// Build the source tarball a release ships.
   Dist {
      /// Where the tarball is written.
      #[arg(long)]
      output: Option<PathBuf>,
   },
   /// Refresh POTFILES.in and the translation template.
   Pot,
   /// Bring every translation catalogue up to date with the template.
   UpdatePo,
   /// Build and run the game out of the source tree.
   Run(run::RunArgs),
   /// Build and run the game under valgrind.
   Valgrind(run::ValgrindArgs),
   /// Install the game.
   #[command(after_help = install::defaults_help())]
   Install(install::InstallArgs),
   /// Build the release packages.
   Package(package::PackageArgs),
   /// Build the documentation.
   #[command(after_help = docs::defaults_help())]
   Docs {
      /// Which sets to build. Defaults to lua and manual, skipping any whose tool is missing.
      #[arg(value_enum)]
      kinds: Vec<docs::Kind>,

      /// Where the built documentation is written.
      #[arg(long)]
      output: Option<PathBuf>,
   },
}

fn main() -> Result<()> {
   let cli = Cli::parse();
   let root = repo_root()?;
   let target = cargo_metadata(&root)?.target_directory;
   let naev = metadata::Metadata::read(&root).map_err(anyhow::Error::msg)?;
   let data_dir = cli.data_dir.unwrap_or_else(|| target.join("dat"));

   match cli.command {
      Command::Data => data::generate(&root, &data_dir),
      Command::Dist { output } => dist::dist(&root, &target, output),
      Command::Pot => i18n::pot(&root, &data_dir, &naev),
      Command::UpdatePo => i18n::update_po(&root, &data_dir, &naev),
      Command::Run(args) => run::run(&root, &target, &data_dir, &args),
      Command::Valgrind(args) => run::valgrind(&root, &target, &data_dir, &args),
      Command::Install(args) => install::install(&root, &target, &data_dir, &naev, &args),
      Command::Package(args) => package::package(&root, &target, &data_dir, &naev, &args),
      Command::Docs { kinds, output } => docs::build(&root, &target, &kinds, output),
   }
}

fn repo_root() -> Result<PathBuf> {
   let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
   manifest
      .parent()
      .map(Path::to_path_buf)
      .context("xtask should live one level below the repo root")
}

#[derive(serde::Deserialize)]
struct CargoMetadata {
   target_directory: PathBuf,
}

// Nothing in the environment carries cargo's target directory, so cargo has to be asked.
fn cargo_metadata(root: &Path) -> Result<CargoMetadata> {
   let output = cargo(root, &["metadata", "--no-deps", "--format-version", "1"])?;
   serde_json::from_slice(&output).context("parsing the output of cargo metadata")
}

/// What a cargo command prints about the workspace at root.
fn cargo(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
   // Under a toolchain override the cargo on PATH isn't the one that invoked us.
   let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
   let output = std::process::Command::new(cargo)
      .args(args)
      .arg("--manifest-path")
      .arg(root.join("Cargo.toml"))
      .output()
      .with_context(|| format!("failed to run cargo {}", args.join(" ")))?;
   if !output.status.success() {
      bail!(
         "cargo {} failed with {}\n{}",
         args.join(" "),
         output.status,
         String::from_utf8_lossy(&output.stderr)
      );
   }
   Ok(output.stdout)
}
