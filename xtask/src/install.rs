use std::{
   fs,
   path::{Path, PathBuf},
   process::Command,
};

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};

use crate::{notices, run::Platform};

// Build files and generator inputs. The generated tree has its own AUTHORS and VERSION.
const SKIP_FILES: &[&str] = &[
   "AUTHORS",
   "VERSION",
   "meson.build",
   "outfits/bioship/generate.py",
   "scripts/meson.build",
];

const SKIP_DIRS: &[&str] = &["outfits/bioship/templates"];

const DEFAULT_BINDIR: &str = "bin";
const DEFAULT_DATADIR: &str = "share";

const ICONS: &[(&str, &str)] = &[
   ("16x16", "logo16.png"),
   ("32x32", "logo32.png"),
   ("64x64", "logo64.png"),
   ("128x128", "logo128.png"),
   ("256x256", "naev.png"),
];

/// A part of the install that a packager can ask for on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Component {
   /// The binary, the data it loads, and the desktop entry around it.
   Game,
   /// The C and Lua references.
   Docs,
}

impl Component {
   fn by_default(self) -> bool {
      match self {
         Component::Game => true,
         Component::Docs => false,
      }
   }
}

#[derive(Args, Debug)]
pub struct InstallArgs {
   /// What to install, defaulting to the game on its own.
   #[arg(value_enum)]
   components: Vec<Component>,

   /// Staging root prepended to every path, for building a package.
   #[arg(long, env = "DESTDIR")]
   destdir: Option<PathBuf>,

   /// Where the install is rooted.
   #[arg(long, default_value = "/usr/local")]
   prefix: PathBuf,

   /// Binary directory, relative to the prefix.
   #[arg(long, default_value = DEFAULT_BINDIR)]
   bindir: PathBuf,

   /// Data directory, relative to the prefix.
   #[arg(long, default_value = DEFAULT_DATADIR)]
   datadir: PathBuf,

   /// Where ndata goes, relative to the prefix. Defaults to <datadir>/naev.
   #[arg(long)]
   ndata_path: Option<PathBuf>,

   // Packages carry the vendored libraries and every licence, whatever the build machine has.
   #[arg(skip)]
   packaged: bool,

   #[command(flatten)]
   build: crate::run::BuildArgs,
}

impl InstallArgs {
   /// The game alone for a package, in the default layout below prefix, staged under destdir if
   /// given.
   pub fn game(destdir: Option<PathBuf>, prefix: PathBuf, build: crate::run::BuildArgs) -> Self {
      Self {
         components: vec![Component::Game],
         destdir,
         prefix,
         bindir: DEFAULT_BINDIR.into(),
         datadir: DEFAULT_DATADIR.into(),
         ndata_path: None,
         packaged: true,
         build,
      }
   }

   /// Puts the binary and its data straight in the prefix, as the Windows packages ship.
   pub fn flat(mut self) -> Self {
      self.bindir = ".".into();
      self.ndata_path = Some(".".into());
      self
   }

   /// Lays the install out as the inside of a macOS app bundle rooted at the prefix.
   pub fn app_bundle(mut self) -> Self {
      self.bindir = "Contents/MacOS".into();
      self.ndata_path = Some("Contents/Resources".into());
      self
   }

   fn ndata(&self) -> PathBuf {
      self
         .ndata_path
         .clone()
         .unwrap_or_else(|| self.datadir.join("naev"))
   }

   // DESTDIR stays out, since the installed game reads from the unstaged path.
   fn pkgdatadir(&self) -> PathBuf {
      self.prefix.join(self.ndata())
   }
}

pub fn defaults_help() -> String {
   let (on, off): (Vec<_>, Vec<_>) = Component::value_variants()
      .iter()
      .partition(|component| component.by_default());
   let names = |components: Vec<&Component>| {
      components
         .iter()
         .filter_map(|component| component.to_possible_value())
         .map(|value| value.get_name().to_owned())
         .collect::<Vec<_>>()
         .join(", ")
   };
   format!(
      "Installed by default: {}\nOn request only:      {}",
      names(on),
      names(off)
   )
}

pub fn install(
   root: &Path,
   target: &Path,
   data_dir: &Path,
   metadata: &crate::metadata::Metadata,
   args: &InstallArgs,
) -> Result<()> {
   let defaults: Vec<Component> = Component::value_variants()
      .iter()
      .copied()
      .filter(|component| component.by_default())
      .collect();
   let wanted = if args.components.is_empty() {
      &defaults
   } else {
      &args.components
   };

   let dest = |rel: &Path| staged(args.destdir.as_deref(), &args.prefix, rel);
   let mut files = 0;
   for component in wanted {
      files += match component {
         Component::Game => game(root, target, data_dir, metadata, args, &dest)?,
         Component::Docs => docs(root, target, args, &dest)?,
      };
   }

   println!(
      "installed {files} files to {}",
      dest(Path::new("")).display()
   );
   Ok(())
}

fn build_engine(root: &Path, args: &InstallArgs) -> Result<()> {
   // Under a toolchain override, the cargo that invoked us isn't the one on PATH.
   let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
   let mut cmd = Command::new(cargo);
   cmd.arg("build")
      .arg("--manifest-path")
      .arg(root.join("Cargo.toml"))
      .arg("--package")
      .arg("naev")
      .env("NAEV_PKGDATADIR", args.pkgdatadir())
      // Stamped as meson stamps its builds, so the installed game reports its commit.
      .env("NAEV_BUILD_VERSION", crate::version::current(root)?);
   if args.packaged {
      cmd.env("NAEV_VENDOR", "always");
   }
   args.build.cargo_args(&mut cmd);

   let status = cmd.status().context("failed to run cargo build")?;
   if !status.success() {
      bail!("cargo build failed with {status}");
   }
   Ok(())
}

fn game(
   root: &Path,
   target: &Path,
   data_dir: &Path,
   metadata: &crate::metadata::Metadata,
   args: &InstallArgs,
   dest: &impl Fn(&Path) -> PathBuf,
) -> Result<usize> {
   // The engine compiles in its data path, so it's built here to match this install.
   build_engine(root, args)?;

   let binary = args.build.binary(target);
   if !binary.is_file() {
      bail!("no binary at {} after building it", binary.display());
   }

   let datadir = &args.datadir;
   let ndata = args.ndata();

   let name = binary.file_name().context("the binary has a file name")?;
   copy(&binary, &dest(&args.bindir.join(name)), 0o755)?;
   let mut files = 1;

   let dat = dest(&ndata.join("dat"));
   files += copy_tree(&root.join("dat"), &dat, SKIP_FILES, SKIP_DIRS)?;

   files += copy_tree(&root.join("assets"), &dat, &[], &[])?;

   // Generated into the usual data dir, so a reinstall reuses it.
   crate::data::generate(root, data_dir)?;
   files += copy_tree(data_dir, &dat, &[], &[])?;

   let licenses = dat.join("LICENSE");
   files += notices::write(root, args.build.target(), args.packaged, &licenses)?;

   // The macOS app and the Steam depots have no other copy.
   for name in ["gpl.txt", "LICENSE"] {
      copy(&root.join(name), &licenses.join(name), 0o644)?;
      files += 1;
   }

   files += match args.build.platform() {
      Platform::FreeDesktop => freedesktop(root, datadir, &metadata.app_id, dest)?,
      Platform::MacOs => macos(root, &ndata, metadata, dest)?,
      Platform::Windows => {
         copy(
            &root.join("extras/logos/logo.ico"),
            &dest(Path::new("logo.ico")),
            0o644,
         )?;
         1
      }
   };
   Ok(files)
}

// Windows and macOS keep everything inside the game's own directory. The desktop names its entry,
// metainfo and icon after the app ID.
fn freedesktop(
   root: &Path,
   datadir: &Path,
   app_id: &str,
   dest: &impl Fn(&Path) -> PathBuf,
) -> Result<usize> {
   let mut files = 0;
   for (name, dir) in [
      (format!("{app_id}.desktop"), datadir.join("applications")),
      (format!("{app_id}.metainfo.xml"), datadir.join("metainfo")),
   ] {
      copy(&root.join(&name), &dest(&dir.join(&name)), 0o644)?;
      files += 1;
   }

   for (size, source) in ICONS {
      let to = datadir
         .join("icons/hicolor")
         .join(size)
         .join(format!("apps/{app_id}.png"));
      copy(&root.join("extras/logos").join(source), &dest(&to), 0o644)?;
      files += 1;
   }

   copy(
      &root.join("naev.6"),
      &dest(&datadir.join("man/man6/naev.6")),
      0o644,
   )?;
   files += 1;

   for name in ["gpl.txt", "LICENSE", "Readme.md"] {
      copy(
         &root.join(name),
         &dest(&datadir.join("doc/naev").join(name)),
         0o644,
      )?;
      files += 1;
   }
   Ok(files)
}

fn macos(
   root: &Path,
   ndata: &Path,
   metadata: &crate::metadata::Metadata,
   dest: &impl Fn(&Path) -> PathBuf,
) -> Result<usize> {
   let template = root.join("extras/macos/Info.plist.in");
   let plist = metadata.fill(
      &fs::read_to_string(&template).with_context(|| format!("reading {}", template.display()))?,
      &crate::version::current(root)?,
   );
   let to = dest(Path::new("Contents/Info.plist"));
   let parent = to.parent().context("every target has a directory")?;
   fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
   fs::write(&to, plist).with_context(|| format!("writing {}", to.display()))?;

   copy(
      &root.join("extras/logos/naev.icns"),
      &dest(&ndata.join("naev.icns")),
      0o644,
   )?;
   Ok(2)
}

fn docs(
   root: &Path,
   target: &Path,
   args: &InstallArgs,
   dest: &impl Fn(&Path) -> PathBuf,
) -> Result<usize> {
   let built = target.join("doc");
   crate::docs::build(
      root,
      target,
      &[crate::docs::Kind::C, crate::docs::Kind::Lua],
      Some(built.clone()),
   )?;

   let mut files = 0;
   for reference in ["c", "lua"] {
      let to = dest(&args.datadir.join("doc/naev").join(reference));
      files += copy_tree(&built.join(reference), &to, &[], &[])?;
   }
   Ok(files)
}

// join replaces the base with an absolute path, so the prefix's root is stripped.
fn staged(destdir: Option<&Path>, prefix: &Path, rel: &Path) -> PathBuf {
   let full = prefix.join(rel);
   match destdir {
      None => full,
      Some(destdir) => destdir.join(full.strip_prefix("/").unwrap_or(&full)),
   }
}

pub(crate) fn copy(from: &Path, to: &Path, mode: u32) -> Result<()> {
   let parent = to.parent().context("every target has a directory")?;
   fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
   fs::copy(from, to).with_context(|| format!("copying {}", from.display()))?;
   set_mode(to, mode)
}

#[cfg(unix)]
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<()> {
   use std::os::unix::fs::PermissionsExt;

   fs::set_permissions(path, fs::Permissions::from_mode(mode))
      .with_context(|| format!("setting the mode on {}", path.display()))
}

#[cfg(not(unix))]
pub(crate) fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
   Ok(())
}

pub(crate) fn copy_tree(
   from: &Path,
   to: &Path,
   skip_files: &[&str],
   skip_dirs: &[&str],
) -> Result<usize> {
   let mut copied = 0;
   let mut pending = vec![PathBuf::new()];
   while let Some(rel) = pending.pop() {
      let dir = from.join(&rel);
      for entry in fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
         let entry = entry.with_context(|| format!("walking {}", dir.display()))?;
         let path = rel.join(entry.file_name());
         // A submodule's .git is a file, and a checkout's a directory.
         if entry.file_name() == ".git" {
            continue;
         }
         // Compared as paths, since Windows walks with backslashes.
         let skipped = |list: &[&str]| list.iter().any(|skip| path == Path::new(skip));

         if entry.path().is_dir() {
            // Python leaves its bytecode caches beside the generators each time they run.
            let cache = entry.file_name() == "__pycache__";
            if !cache && !skipped(skip_dirs) {
               pending.push(path);
            }
         } else if !skipped(skip_files) {
            copy(&entry.path(), &to.join(&path), 0o644)?;
            copied += 1;
         }
      }
   }
   Ok(copied)
}
