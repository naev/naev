use std::{
   collections::{BTreeSet, HashMap},
   fs,
   path::{Path, PathBuf},
   process::Command,
};

use anyhow::{Context, Result, bail};

const STD_FILE: &str = "RUST-STD.html";

#[derive(serde::Deserialize)]
struct Metadata {
   packages: Vec<Package>,
}

#[derive(serde::Deserialize)]
struct Package {
   name: String,
   version: String,
   authors: Vec<String>,
   license: Option<String>,
   repository: Option<String>,
   // None for the workspace's own.
   source: Option<String>,
   manifest_path: PathBuf,
}

/// Something the game includes. Licences of code it bundles are apart, since they don't cover it.
struct Part {
   title: String,
   own: Vec<String>,
   bundled: Vec<String>,
}

/// Writes the licences of what a build for target includes, and returns the number of files.
/// Packages cover every target, since some share their data, and fail if a licence is missing.
pub fn write(root: &Path, target: Option<&str>, packaged: bool, dir: &Path) -> Result<usize> {
   let target = match target {
      _ if packaged => None,
      Some(target) => Some(target.into()),
      None => Some(rustc("host-tuple")?),
   };
   let mut parts = crates(root, target.as_deref())?;
   parts.extend(vendored(root)?);
   let mut missing: Vec<String> = parts
      .iter()
      .filter(|part| part.own.is_empty())
      .map(|part| part.title.clone())
      .collect();

   fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
   let file = dir.join("NOTICES.txt");
   fs::write(&file, render(&parts)).with_context(|| format!("writing {}", file.display()))?;
   let mut files = 1;

   let std = Path::new(&rustc("sysroot")?).join("share/doc/rust/COPYRIGHT-library.html");
   if std.is_file() {
      crate::install::copy(&std, &dir.join(STD_FILE), 0o644)?;
      files += 1;
   } else {
      missing.push(format!("the Rust standard library, in {}", std.display()));
   }

   if !missing.is_empty() {
      let missing = missing.join("\n  ");
      if packaged {
         bail!("no licence found for:\n  {missing}");
      }
      eprintln!("install: no licence found for:\n  {missing}");
   }
   Ok(files)
}

/// Checks that dat/LICENSE covers every library a package bundles, given by file name.
pub fn check_bundled<'a>(root: &Path, files: impl IntoIterator<Item = &'a str>) -> Result<()> {
   let texts = entries(&root.join("dat/LICENSE"))?
      .iter()
      .map(|path| read(path))
      .collect::<Result<Vec<_>>>()?;
   // The first line of each names what it covers, without versions.
   let covered: Vec<&str> = texts
      .iter()
      .filter_map(|text| text.lines().next())
      .flat_map(str::split_whitespace)
      .map(|name| name.trim_end_matches([',', ':']))
      .collect();
   let missing: Vec<&str> = files
      .into_iter()
      .filter(|file| !covered.iter().any(|name| is_version_of(file, name)))
      .collect();
   if missing.is_empty() {
      return Ok(());
   }

   let missing = missing.join("\n  ");
   // A native build bundles whatever that machine has installed.
   if cfg!(any(windows, target_os = "macos")) {
      eprintln!("package: no file in dat/LICENSE names these on its first line:\n  {missing}");
      return Ok(());
   }
   bail!("no file in dat/LICENSE names these on its first line:\n  {missing}");
}

/// Whether file is the library with that name, such as libz.so.1 and libz.
fn is_version_of(file: &str, name: &str) -> bool {
   file
      .strip_prefix(name)
      .is_some_and(|rest| !rest.starts_with(|next: char| next.is_alphabetic() || next == '_'))
}

fn rustc(print: &str) -> Result<String> {
   let output = Command::new("rustc")
      .args(["--print", print])
      .output()
      .context("failed to run rustc")?;
   if !output.status.success() {
      bail!("rustc --print {print} failed with {}", output.status);
   }
   let printed = String::from_utf8(output.stdout).context("rustc printed invalid UTF-8")?;
   Ok(printed.trim_end().into())
}

fn crates(root: &Path, target: Option<&str>) -> Result<Vec<Part>> {
   let packages = linked(root, target)?;
   let mut parts = packages
      .iter()
      .map(|package| {
         let dir = package
            .manifest_path
            .parent()
            .context("a manifest has a directory")?;
         let (own, bundled) = license_files(dir)?;
         Ok(Part {
            title: title(package),
            own,
            bundled,
         })
      })
      .collect::<Result<Vec<_>>>()?;

   // A workspace often only packs its licence into the main crate.
   let by_repository: HashMap<&str, Vec<String>> = packages
      .iter()
      .zip(&parts)
      .filter(|(_, part)| !part.own.is_empty())
      .filter_map(|(package, part)| Some((repository(package)?, part.own.clone())))
      .collect();
   for (package, part) in packages.iter().zip(&mut parts) {
      if part.own.is_empty() {
         part.own = repository(package)
            .and_then(|repository| by_repository.get(repository).cloned())
            .unwrap_or_else(|| standard_texts(package));
      }
   }
   Ok(parts)
}

/// Every third-party crate the game depends on, less the build-only ones.
fn linked(root: &Path, target: Option<&str>) -> Result<Vec<Package>> {
   // cargo metadata resolves the workspace as a whole, so it lists crates the game never enables.
   let tree = crate::cargo(
      root,
      &[
         "tree",
         "--package=naev",
         "--edges=normal",
         "--prefix=none",
         "--format={p}",
         "--target",
         target.unwrap_or("all"),
      ],
   )?;
   let tree = String::from_utf8(tree).context("cargo tree printed invalid UTF-8")?;
   let used: BTreeSet<(&str, &str)> = tree
      .lines()
      .map(|line| {
         let mut words = line.split(' ');
         Some((words.next()?, words.next()?.strip_prefix('v')?))
      })
      .collect::<Option<_>>()
      .context("cargo tree printed something other than names and versions")?;

   let mut args = vec!["metadata", "--format-version=1"];
   // Without this, cargo wants the crates of every platform downloaded.
   if let Some(target) = target {
      args.extend(["--filter-platform", target]);
   }
   let metadata: Metadata = serde_json::from_slice(&crate::cargo(root, &args)?)
      .context("parsing the output of cargo metadata")?;
   let mut packages: Vec<Package> = metadata
      .packages
      .into_iter()
      .filter(|package| {
         package.source.is_some()
            && used.contains(&(package.name.as_str(), package.version.as_str()))
      })
      .collect();
   packages.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
   Ok(packages)
}

fn title(package: &Package) -> String {
   let Package { name, version, .. } = package;
   let license = package.license.as_deref().unwrap_or("no licence named");
   // The MPL asks for where to get the source.
   let git = package
      .source
      .as_deref()
      .and_then(|source| source.strip_prefix("git+"));
   let source = git.map_or_else(
      || format!("https://crates.io/crates/{name}/{version}"),
      Into::into,
   );
   format!("{name} {version} ({license}), {source}")
}

/// Crates from one repository write its address slightly differently.
fn repository(package: &Package) -> Option<&str> {
   let repository = package.repository.as_deref()?.trim_end_matches('/');
   Some(repository.strip_suffix(".git").unwrap_or(repository))
}

/// A crate's own licence texts, and those further down for code it bundles.
fn license_files(dir: &Path) -> Result<(Vec<String>, Vec<String>)> {
   let (mut own, mut bundled) = (Vec::new(), Vec::new());
   for path in entries(dir)? {
      let named = is_license(&path);
      let texts = licenses_in(&path, named)?;
      if named { &mut own } else { &mut bundled }.extend(texts);
   }
   Ok((own, bundled))
}

/// The licence texts at path, which is everything there once it's named as a licence.
fn licenses_in(path: &Path, named: bool) -> Result<Vec<String>> {
   if path.is_dir() {
      let mut texts = Vec::new();
      for path in entries(path)? {
         texts.extend(licenses_in(&path, named || is_license(&path))?);
      }
      return Ok(texts);
   }
   // Some crates have modules named after licences or copying.
   if named && path.extension().is_none_or(|ext| ext != "rs") {
      return Ok(vec![read(path)?]);
   }
   Ok(Vec::new())
}

fn is_license(path: &Path) -> bool {
   let name = name(path).to_lowercase();
   [
      "copying",
      "copyright",
      "licence",
      "license",
      "notice",
      "patents",
   ]
   .iter()
   .any(|word| name.contains(word))
}

/// The standard text of each licence a crate names, for one published without any.
fn standard_texts(package: &Package) -> Vec<String> {
   let license = package.license.as_deref().unwrap_or_default();
   let Ok(license) = spdx::Expression::parse_mode(license, spdx::ParseMode::LAX) else {
      return Vec::new();
   };
   // Authors are written as Name <address>.
   let authors: Vec<&str> = package
      .authors
      .iter()
      .filter_map(|author| author.split(" <").next())
      .collect();
   let holders = match authors.as_slice() {
      [] => format!("the {} authors", package.name),
      authors => authors.join(", "),
   };
   license
      .requirements()
      .filter_map(|requirement| requirement.req.license.id())
      .map(|id| {
         // How the MIT and BSD texts leave room for the copyright holders.
         ["<year> <copyright holders>", "<year> <owner>"]
            .iter()
            .fold(id.text().to_owned(), |text, blank| {
               text.replace(blank, &holders)
            })
      })
      .collect()
}

/// The libraries naevc builds from its own copies.
fn vendored(root: &Path) -> Result<Vec<Part>> {
   #[derive(serde::Deserialize)]
   struct Manifest {
      upstream: Upstream,
   }
   #[derive(serde::Deserialize)]
   #[serde(rename_all = "kebab-case")]
   struct Upstream {
      project: String,
      license: String,
      license_files: Vec<PathBuf>,
   }

   entries(&root.join("naevc/vendor"))?
      .into_iter()
      .filter(|dir| dir.is_dir())
      .map(|dir| {
         let path = dir.join("vendor.toml");
         let Manifest { upstream } =
            toml::from_str(&read(&path)?).with_context(|| format!("parsing {}", path.display()))?;
         Ok(Part {
            title: format!(
               "{} ({}), {}",
               name(&dir),
               upstream.license,
               upstream.project
            ),
            own: upstream
               .license_files
               .iter()
               .map(|file| read(&dir.join(file)))
               .collect::<Result<_>>()?,
            bundled: Vec::new(),
         })
      })
      .collect()
}

fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
   let mut paths = fs::read_dir(dir)
      .and_then(|entries| {
         entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()
      })
      .with_context(|| format!("reading {}", dir.display()))?;
   paths.sort();
   Ok(paths)
}

fn name(path: &Path) -> String {
   path
      .file_name()
      .map(|name| name.to_string_lossy().into_owned())
      .unwrap_or_default()
}

// Not every licence file is UTF-8.
fn read(path: &Path) -> Result<String> {
   let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
   Ok(String::from_utf8_lossy(&bytes).replace("\r\n", "\n"))
}

/// Lists each distinct text once, under everything it covers.
fn render(parts: &[Part]) -> String {
   let mut groups: Vec<(&str, BTreeSet<&str>)> = Vec::new();
   let mut known = HashMap::new();
   for part in parts {
      for text in part.own.iter().chain(&part.bundled) {
         // Copies often differ only in how they're wrapped.
         let words: Vec<&str> = text.split_whitespace().collect();
         let group = *known.entry(words).or_insert_with(|| {
            groups.push((text, BTreeSet::new()));
            groups.len() - 1
         });
         groups[group].1.insert(&part.title);
      }
   }

   let rule = "=".repeat(80);
   let mut out = format!(
      "Naev uses the Rust crates and C libraries below, each under its own licence.\n\
       Every licence follows the names of what it covers. LICENSE covers Naev itself,\n\
       and {STD_FILE} the Rust standard library. The LICENSE-*.txt files cover\n\
       bundled libraries and code from other projects.\n"
   );
   for (text, titles) in groups {
      let titles = titles.into_iter().collect::<Vec<_>>().join("\n");
      let text = text.trim_matches('\n').trim_end();
      out.push_str(&format!("\n{rule}\n{titles}\n\n{text}\n"));
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn part(title: &str, texts: &[&str]) -> Part {
      Part {
         title: title.into(),
         own: texts.iter().map(|&text| text.into()).collect(),
         bundled: Vec::new(),
      }
   }

   fn package(license: &str, authors: &[&str]) -> Package {
      Package {
         name: "example".into(),
         version: "1.0.0".into(),
         authors: authors.iter().map(|&author| author.into()).collect(),
         license: Some(license.into()),
         repository: None,
         source: None,
         manifest_path: PathBuf::new(),
      }
   }

   #[test]
   fn a_shared_text_appears_once_under_every_name() {
      let out = render(&[
         part("a", &["MIT\nCopyright A"]),
         part("b", &["MIT\nCopyright B", "Apache"]),
         part("c", &["MIT  Copyright A\n"]),
      ]);
      assert!(out.contains("a\nc\n\nMIT\nCopyright A\n"));
      assert!(out.contains("b\n\nMIT\nCopyright B\n"));
      assert_eq!(out.matches("Copyright A").count(), 1);
   }

   #[cfg(not(any(windows, target_os = "macos")))]
   #[test]
   fn a_bundled_library_needs_a_licence() {
      let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
      check_bundled(&root, ["libphysfs.so.1", "zlib1.dll"]).expect("dat/LICENSE covers both");
      let error = check_bundled(&root, ["libphysfs.so.1", "libunknown.so.1"])
         .expect_err("nothing covers it")
         .to_string();
      assert!(error.contains("libunknown.so.1") && !error.contains("libphysfs"));
   }

   #[test]
   fn libraries_match_their_name_in_any_version() {
      for (file, name) in [
         ("libz.so.1", "libz"),
         ("libdav1d-7.dll", "libdav1d"),
         ("OpenAL32.dll", "OpenAL32"),
         ("libgcc_s_seh-1.dll", "libgcc_s_seh"),
      ] {
         assert!(is_version_of(file, name), "{file} is {name}");
      }
      assert!(!is_version_of("libzstd.so.1", "libz"));
      assert!(!is_version_of("SDL3_image.dll", "SDL3"));
      assert!(!is_version_of("libiconv.2.dylib", "iconv"));
   }

   #[test]
   fn a_crates_own_licences_stay_apart_from_bundled_ones() {
      let scratch = std::env::temp_dir().join(format!("xtask-notices-{}", std::process::id()));
      for (file, text) in [
         ("license-mit", "own"),
         ("LICENSES/Zlib.txt", "own folder"),
         ("src/layout/DRUID_LICENSE", "bundled"),
         ("src/copying.rs", "code"),
         ("src/LicenseProtection/mod.rs", "code"),
         ("README.md", "readme"),
      ] {
         let path = scratch.join(file);
         let dir = path.parent().expect("every file is in a folder");
         fs::create_dir_all(dir).expect("scratch dir is writable");
         fs::write(&path, text).expect("scratch dir is writable");
      }

      let (mut own, bundled) = license_files(&scratch).expect("the files are readable");
      fs::remove_dir_all(&scratch).expect("scratch dir is writable");
      own.sort();
      assert_eq!(own, ["own", "own folder"]);
      assert_eq!(bundled, ["bundled"]);
   }

   #[test]
   fn a_crate_without_a_text_gets_the_standard_ones() {
      let texts = standard_texts(&package(
         "MIT/Apache-2.0",
         &["A. Person <a@example.com>", "B"],
      ));
      assert_eq!(texts.len(), 2);
      assert!(texts[0].contains("Copyright (c) A. Person, B\n"));

      let texts = standard_texts(&package("BSD-3-Clause", &[]));
      assert!(texts[0].contains("Copyright (c) the example authors."));

      assert!(standard_texts(&package("See the website", &[])).is_empty());
   }
}
