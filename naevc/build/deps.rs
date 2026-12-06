use std::path::PathBuf;

pub struct Deps {
   pub include_paths: Vec<PathBuf>,
   pub have_luajit: bool,
   pub have_tracy: bool,
}

pub fn probe() -> Deps {
   let mut include_paths = Vec::new();

   include_paths.extend(required("sdl3", Some("3.2.0")));
   for name in ["opus", "freetype2", "openal"] {
      include_paths.extend(required(name, None));
   }

   // Probing emits link flags, so stop at the first Lua found.
   let luajit = optional("luajit");
   let have_luajit = luajit.is_some();
   let lua = luajit
      .or_else(|| {
         ["lua51", "lua5.1", "lua"]
            .iter()
            .find_map(|name| optional(name))
      })
      .unwrap_or_else(|| missing("luajit or lua5.1", "LuaJIT (preferred) or Lua 5.1"));
   include_paths.extend(lua);

   // These can lack a pkg-config file, like libxml2 in the macOS SDK.
   for (package, library) in [("libxml-2.0", "xml2"), ("physfs", "physfs")] {
      match optional(package) {
         Some(paths) => include_paths.extend(paths),
         None if has_library(library) => link_lib(library),
         None => missing(library, package),
      }
   }

   link_platform();

   let have_tracy = probe_tracy(&mut include_paths);

   Deps {
      include_paths,
      have_luajit,
      have_tracy,
   }
}

fn link_lib(name: &str) {
   println!("cargo:rustc-link-lib={name}");
}

fn link_platform() {
   let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
   match target_os.as_str() {
      "macos" => {
         println!("cargo:rustc-link-lib=framework=Foundation");
      }
      "windows" => {
         // GLAD needs dlopen; dlfcn-win32 provides it on Windows.
         println!("cargo:rustc-link-lib=dl");
      }
      _ => {
         println!("cargo:rustc-link-lib=m");
         println!("cargo:rustc-link-lib=dl");
      }
   }
}

fn probe_tracy(include_paths: &mut Vec<PathBuf>) -> bool {
   if std::env::var_os("CARGO_FEATURE_TRACY").is_none() {
      return false;
   }
   match optional("tracy") {
      Some(paths) => {
         include_paths.extend(paths);
         true
      }
      None => missing("tracy", "the tracy profiler"),
   }
}

fn required(name: &str, version: Option<&str>) -> Vec<PathBuf> {
   let mut cfg = pkg_config::Config::new();
   if let Some(version) = version {
      cfg.atleast_version(version);
   }
   match cfg.probe(name) {
      Ok(lib) => lib.include_paths,
      Err(_) => {
         let what = match version {
            Some(v) => format!("{name} >= {v}"),
            None => name.to_string(),
         };
         missing(name, &what)
      }
   }
}

fn optional(name: &str) -> Option<Vec<PathBuf>> {
   pkg_config::Config::new()
      .probe(name)
      .ok()
      .map(|lib| lib.include_paths)
}

fn has_library(name: &str) -> bool {
   links(name, "int main(void) { return 0; }\n", name)
}

/// Links `program` against `library` with LDFLAGS, whose -L dirs then go to the final link.
pub fn links(name: &str, program: &str, library: &str) -> bool {
   println!("cargo:rerun-if-env-changed=LDFLAGS");
   let ldflags = std::env::var("LDFLAGS").unwrap_or_default();
   let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
   let probe_dir = out_dir.join("libprobe");
   let src = probe_dir.join(format!("{name}.c"));
   if std::fs::create_dir_all(&probe_dir).is_err() || std::fs::write(&src, program).is_err() {
      return false;
   }
   let Ok(compiler) = cc::Build::new()
      .warnings(false)
      .cargo_metadata(false)
      .cargo_warnings(false)
      .cargo_output(false)
      .try_get_compiler()
   else {
      return false;
   };
   let linked = std::process::Command::new(compiler.path())
      .args(compiler.args())
      .arg(&src)
      .args(ldflags.split_whitespace())
      .arg(format!("-l{library}"))
      .arg("-o")
      .arg(probe_dir.join(name))
      .output()
      .is_ok_and(|out| out.status.success());
   if linked {
      for dir in library_dirs(&ldflags) {
         println!("cargo:rustc-link-search=native={dir}");
      }
   }
   linked
}

/// The -L dirs in linker flags.
fn library_dirs(flags: &str) -> Vec<&str> {
   let mut words = flags.split_whitespace();
   let mut dirs = Vec::new();
   while let Some(word) = words.next() {
      match word.strip_prefix("-L") {
         Some("") => dirs.extend(words.next()),
         Some(dir) => dirs.push(dir),
         None => {}
      }
   }
   dirs
}

fn missing(name: &str, what: &str) -> ! {
   panic!("could not find {what}. Install the {name} development package.")
}
