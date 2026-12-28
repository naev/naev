use std::{
   collections::BTreeSet,
   env, fs,
   path::{Path, PathBuf},
   process::Command,
};

use anyhow::{Context, Result, bail};
use goblin::mach::MachO;

use super::{Job, run};
use crate::{
   install::InstallArgs,
   run::{Platform, on_path},
};

/// The architectures the app can hold, by target triple and by the name Apple's tools use.
const ARCHS: &[(&str, &str)] = &[
   ("x86_64-apple-darwin", "x86_64"),
   ("aarch64-apple-darwin", "arm64"),
];

// The executable finds the bundled dylibs through this rpath.
const FRAMEWORKS_RPATH: &str = "@executable_path/../Frameworks";

/// The app, zipped for the Steam depot.
pub(super) fn zip(job: &Job, output: &Path) -> Result<()> {
   let app = app(job)?;
   let out = output.join("naev-macos");
   fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
   let zip = out.join("naev-macos.zip");
   let base = app.parent().context("the app has a directory")?;
   crate::archive::zip(&zip, base, &["Naev.app"])?;
   println!("wrote {}", zip.display());
   Ok(())
}

/// The app on an HFS+ disk image, beside a link to /Applications to drag it onto.
pub(super) fn dmg(job: &Job, output: &Path) -> Result<()> {
   let app = app(job)?;
   let assets = job.root.join("extras/macos/dmg_assets");
   let work = job.target.join("dmg");
   if work.exists() {
      fs::remove_dir_all(&work).with_context(|| format!("clearing {}", work.display()))?;
   }
   fs::create_dir_all(&work).with_context(|| format!("creating {}", work.display()))?;

   // Arbitrary headroom on top of the files, enough for HFS+'s own metadata.
   const HEADROOM: u64 = 50 * 1024 * 1024;
   let image = work.join("naev-macos.hfsplus");
   fs::File::create(&image)
      .and_then(|file| file.set_len(size(&assets)? + size(&app)? + HEADROOM))
      .with_context(|| format!("creating {}", image.display()))?;

   let mut mkfs = Command::new("mkfs.hfsplus");
   mkfs.arg("-v").arg(&job.metadata.name).arg(&image);
   run(mkfs, "mkfs.hfsplus")?;
   for command in [
      vec!["addall".into(), assets.into_os_string(), "/".into()],
      vec!["mkdir".into(), "/Naev.app".into()],
      vec!["addall".into(), app.into_os_string(), "/Naev.app".into()],
      vec![
         "symlink".into(),
         "/Applications".into(),
         "/Applications".into(),
      ],
   ] {
      let mut hfsplus = Command::new("hfsplus");
      hfsplus.arg(&image).args(command);
      run(hfsplus, "hfsplus")?;
   }

   let out = output.join("naev-macos");
   fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
   let dmg = out.join("naev-macos.dmg");
   let mut build = Command::new("dmg");
   build
      .args(["-c", "lzma", "-l", "8", "build"])
      .arg(&image)
      .arg(&dmg);
   run(build, "dmg")?;
   fs::remove_file(&image).with_context(|| format!("removing {}", image.display()))?;
   println!("wrote {}", dmg.display());
   Ok(())
}

/// The total size of the files under a directory.
fn size(dir: &Path) -> std::io::Result<u64> {
   let mut total = 0;
   for entry in fs::read_dir(dir)? {
      let entry = entry?;
      let meta = entry.metadata()?;
      total += if meta.is_dir() {
         size(&entry.path())?
      } else {
         meta.len()
      };
   }
   Ok(total)
}

/// Builds, bundles and merges the architectures into one signed Naev.app, once per run.
fn app(job: &Job) -> Result<PathBuf> {
   if let Some(app) = job.macos_app.get() {
      return Ok(app.clone());
   }
   let host = format!("{}-apple-darwin", env::consts::ARCH);
   let wanted = match job.args.build.target() {
      Some(target) => Some(target),
      // A Mac's libraries usually cover only its own architecture.
      None if cfg!(target_os = "macos") => Some(host.as_str()),
      None => None,
   };
   let archs: Vec<_> = ARCHS
      .iter()
      .filter(|(triple, _)| wanted.is_none_or(|wanted| wanted == *triple))
      .collect();
   if archs.is_empty() {
      bail!(
         "the macOS app builds for x86_64-apple-darwin or aarch64-apple-darwin, not {}",
         wanted.unwrap_or_default()
      );
   }
   let work = job.target.join("macos");
   if work.exists() {
      fs::remove_dir_all(&work).with_context(|| format!("clearing {}", work.display()))?;
   }

   let mut thin = Vec::new();
   for (triple, arch) in archs {
      let app = work.join(arch).join("Naev.app");
      let install =
         InstallArgs::game(None, app.clone(), job.args.build.for_target(triple)).app_bundle();
      crate::install::install(job.root, job.target, job.data_dir, job.metadata, &install)?;
      bundle_dylibs(job.root, &app, triple)?;
      thin.push(app);
   }

   let app = if let [only] = thin.as_slice() {
      only.clone()
   } else {
      let universal = work.join("universal/Naev.app");
      merge(&thin, &universal)?;
      universal
   };
   debug_symbols(&app)?;
   sign(&app, &job.root.join("extras/macos/entitlements.plist"))?;

   Ok(job.macos_app.get_or_init(|| app).clone())
}

/// Signs the app ad hoc, which Apple Silicon needs before it runs anything.
fn sign(app: &Path, entitlements: &Path) -> Result<()> {
   if cfg!(target_os = "macos") && !on_path("rcodesign") {
      return codesign(app, entitlements);
   }
   let mut sign = Command::new("rcodesign");
   sign
      .arg("sign")
      .arg("-e")
      .arg(entitlements)
      // rcodesign signs every Mach-O it finds, the dSYM's DWARF included. Excluded files stay sealed.
      .args(["--exclude", "**/*.dSYM/**"])
      .arg(app);
   run(sign, "rcodesign sign")
}

/// Signs with Apple's codesign, which wants nested code signed before the bundle around it.
fn codesign(app: &Path, entitlements: &Path) -> Result<()> {
   let adhoc = || {
      let mut cmd = Command::new("codesign");
      cmd.args(["--force", "--sign", "-"]);
      cmd
   };
   let frameworks = app.join("Contents/Frameworks");
   for entry in
      fs::read_dir(&frameworks).with_context(|| format!("reading {}", frameworks.display()))?
   {
      let dylib = entry
         .with_context(|| format!("reading {}", frameworks.display()))?
         .path();
      let mut sign = adhoc();
      sign.arg(&dylib);
      run(sign, "codesign")?;
   }
   let mut sign = adhoc();
   sign.arg("--entitlements").arg(entitlements).arg(app);
   run(sign, "codesign")
}

fn executable(app: &Path) -> PathBuf {
   app.join("Contents/MacOS")
      .join(Platform::MacOs.executable())
}

/// Copies every dylib the executable loads, other than the system's, into Contents/Frameworks,
/// and points each load at @rpath.
fn bundle_dylibs(root: &Path, app: &Path, triple: &str) -> Result<()> {
   let frameworks = app.join("Contents/Frameworks");
   fs::create_dir_all(&frameworks).with_context(|| format!("creating {}", frameworks.display()))?;
   let exe = executable(app);
   let sysroot = sysroot(triple);

   let mut bundled = BTreeSet::new();
   // Each file to rewrite, and the directory its @loader_path rpaths were written against.
   let mut pending = vec![(exe.clone(), exe.parent().map(Path::to_path_buf))];
   while let Some((file, loader)) = pending.pop() {
      let bytes = fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
      let macho = MachO::parse(&bytes, 0).with_context(|| format!("parsing {}", file.display()))?;

      let mut rewrite = xcrun("install_name_tool");
      if file == exe {
         rewrite.args(["-add_rpath", FRAMEWORKS_RPATH]);
      } else {
         rewrite
            .arg("-id")
            .arg(format!("@rpath/{}", file_name(&file)?));
      }
      // goblin lists the file itself first, as "self".
      for &lib in macho.libs.iter().skip(1) {
         if lib.starts_with("/usr/lib/") || lib.starts_with("/System/") {
            continue;
         }
         let source = locate(lib, &macho.rpaths, loader.as_deref(), sysroot.as_deref())
            .with_context(|| {
               format!(
                  "{} needs {lib}, which isn't on this machine",
                  file.display()
               )
            })?;
         let name = file_name(Path::new(lib))?;
         if bundled.insert(name.clone()) {
            let copy = frameworks.join(&name);
            fs::copy(&source, &copy).with_context(|| format!("copying {}", source.display()))?;
            // MacPorts installs its dylibs read-only.
            crate::install::set_mode(&copy, 0o644)?;
            pending.push((copy, source.parent().map(Path::to_path_buf)));
         }
         rewrite
            .arg("-change")
            .arg(lib)
            .arg(format!("@rpath/{name}"));
      }
      // Rpaths into the build machine mean nothing on a player's.
      for rpath in macho.rpaths.iter().filter(|rpath| !rpath.starts_with('@')) {
         rewrite.arg("-delete_rpath").arg(rpath);
      }
      rewrite.arg(&file);
      run(rewrite, "install_name_tool")?;
   }
   crate::notices::check_bundled(root, bundled.iter().map(String::as_str))?;
   println!("bundled {} dylibs for {triple}", bundled.len());
   Ok(())
}

/// Where a load command's dylib is on this machine.
fn locate(
   lib: &str,
   rpaths: &[&str],
   loader: Option<&Path>,
   sysroot: Option<&Path>,
) -> Option<PathBuf> {
   let candidates: Vec<PathBuf> = if let Some(rest) = lib.strip_prefix("@rpath/") {
      rpaths
         .iter()
         .filter_map(|rpath| match rpath.strip_prefix("@loader_path") {
            Some(tail) => loader.map(|dir| dir.join(tail.trim_start_matches('/'))),
            None => Some(PathBuf::from(rpath)),
         })
         .map(|dir| dir.join(rest))
         .collect()
   } else if lib.starts_with('/') {
      // On a cross host the install names point into the target's sysroot.
      sysroot
         .map(|root| root.join(lib.trim_start_matches('/')))
         .into_iter()
         .chain([PathBuf::from(lib)])
         .collect()
   } else {
      Vec::new()
   };
   candidates.into_iter().find(|path| path.is_file())
}

/// Merges the thin bundles into one, with a universal executable and dylibs.
fn merge(thin: &[PathBuf], universal: &Path) -> Result<()> {
   let first = thin.first().context("there's at least one architecture")?;
   // Info.plist and the data are the same for every architecture.
   crate::install::copy_tree(first, universal, &[], &[])?;

   let exe = executable(Path::new(""));
   let mut machos = BTreeSet::from([exe.clone()]);
   for app in thin {
      let frameworks = app.join("Contents/Frameworks");
      for entry in
         fs::read_dir(&frameworks).with_context(|| format!("reading {}", frameworks.display()))?
      {
         let entry = entry.with_context(|| format!("reading {}", frameworks.display()))?;
         machos.insert(Path::new("Contents/Frameworks").join(entry.file_name()));
      }
   }
   for rel in &machos {
      let slices: Vec<PathBuf> = thin
         .iter()
         .map(|app| app.join(rel))
         .filter(|path| path.is_file())
         .collect();
      fat(&slices, &universal.join(rel))?;
   }
   crate::install::set_mode(&universal.join(&exe), 0o755)
}

/// Collects the executable's debug info into a dSYM beside it, where Rust's backtraces
/// look for one.
fn debug_symbols(app: &Path) -> Result<()> {
   let exe = executable(app);
   // osxcross only has a dsymutil when it was built with one, so this is LLVM's or Xcode's.
   let mut dsymutil = Command::new("dsymutil");
   dsymutil.arg(&exe).arg("-o").arg(exe.with_extension("dSYM"));
   run(dsymutil, "dsymutil")
}

/// Writes one file holding every slice, or a copy when only one architecture has it.
fn fat(slices: &[PathBuf], out: &Path) -> Result<()> {
   match slices {
      [] => bail!("no architecture has {}", out.display()),
      [only] => {
         fs::copy(only, out).with_context(|| format!("copying {}", only.display()))?;
      }
      _ => {
         let mut create = xcrun("lipo");
         create.args(slices).arg("-create").arg("-output").arg(out);
         run(create, "lipo")?;
      }
   }
   Ok(())
}

/// An Xcode tool, through the xcrun that finds it on a Mac and in osxcross alike.
fn xcrun(tool: &str) -> Command {
   let mut cmd = Command::new("xcrun");
   cmd.arg(tool);
   cmd
}

/// The sysroot pkg-config found this target's libraries in, when cross-building.
fn sysroot(triple: &str) -> Option<PathBuf> {
   env::var_os(format!(
      "PKG_CONFIG_SYSROOT_DIR_{}",
      triple.replace('-', "_")
   ))
   .map(PathBuf::from)
}

fn file_name(path: &Path) -> Result<String> {
   Ok(path
      .file_name()
      .with_context(|| format!("{} has no file name", path.display()))?
      .to_string_lossy()
      .into_owned())
}
