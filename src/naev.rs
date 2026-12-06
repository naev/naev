#![allow(clippy::not_unsafe_ptr_arg_deref)]
pub use anyhow;
use anyhow::{Error, Result};
use formatx::formatx;
use fs_err as fs;
use ndata::env;
use nlog::{debug, debugx, info, infox, warn, warn_err};
use sdl3 as sdl;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_uint}; // Re-export for outter rust shenanigans
use std::path::{Path, PathBuf};
use tracing::instrument;

#[link(name = "naev")]
unsafe extern "C" {
   /// Main function in C
   pub fn naev_main() -> c_int;
}

mod asteroid;
mod commodity;
mod damagetype;
mod faction;
mod gatherable;
mod hook;
mod input;
mod linebreak;
mod linopt;
mod nebula;
mod nlua;
mod outfit;
mod pilot;
mod player;
mod plugin;
mod rng;
mod safelanes;
mod ship;
mod slots;
mod spfx;
mod spob;
mod system;
mod lua {
   pub mod ryaml;
}

use gettext::gettext;

use std::sync::atomic::AtomicBool;
static _QUIT: AtomicBool = AtomicBool::new(false);

/// File we create on startup to see if startup process crashed
const STARTUP_CRASH_FILE: &str = ".startup_crash";

/// Restarts the process, *should* be cross-platform
pub fn restart() -> Result<()> {
   use std::env;
   #[cfg(windows)]
   // Unable to recreate process, so just spawn new and kill current
   return match std::process::Command::new(env::current_exe()?)
      .args(&std::env::args_os().skip(1).collect::<Vec<_>>())
      .envs(std::env::vars_os())
      .spawn()
   {
      Ok(_) => std::process::exit(0),
      Err(e) => Err(e.into()),
   };
   #[cfg(unix)]
   {
      use std::os::unix::process::CommandExt;
      let e = std::process::Command::new(env::current_exe()?)
         .args(env::args_os().skip(1).collect::<Vec<_>>())
         .envs(std::env::vars_os())
         .exec();
      // Only reached if an error occurred.
      Err(e.into())
   }
   #[cfg(all(not(unix), not(windows)))]
   compile_error!("Platform needs restart implementation");
}
#[unsafe(no_mangle)]
pub extern "C" fn naev_restart() -> c_int {
   match restart() {
      Ok(()) => 0,
      Err(e) => {
         warn_err!(e);
         1
      }
   }
}

/// What the binary was started to do.
enum Mode {
   Game,
   /// Load the game data, run a Lua script with the game's API, and exit.
   Script {
      path: PathBuf,
      code: Vec<u8>,
      args: Vec<String>,
   },
}

impl Mode {
   /// Splits the command line at `--lua FILE` or `--lua=FILE`. The game reads the options before
   /// it, and the script gets everything after. The script is read now, so a wrong path fails
   /// before the data loads.
   fn from_args(mut args: Vec<String>) -> Result<(Mode, Vec<String>)> {
      let Some(at) = args
         .iter()
         .position(|arg| arg == "--lua" || arg.starts_with("--lua="))
      else {
         return Ok((Mode::Game, args));
      };
      let mut rest = args.split_off(at).into_iter();
      let flag = rest.next().unwrap_or_default();
      let path = match flag.strip_prefix("--lua=") {
         Some(path) => path.to_string(),
         None => rest.next().unwrap_or_default(),
      };
      if path.is_empty() {
         anyhow::bail!("--lua needs the path of a Lua script");
      }
      let code = fs::read(&path)?;
      let mode = Mode::Script {
         path: path.into(),
         code,
         args: rest.collect(),
      };
      Ok((mode, args))
   }

   fn script(&self) -> bool {
      matches!(self, Mode::Script { .. })
   }
}

/// Entry Point
pub fn naev() -> Result<()> {
   let (mode, args) = Mode::from_args(std::env::args().collect())?;

   // Hack for plugin manager mode
   if args.iter().skip(1).any(|a| a == "--pluginmanager") {
      setup_logging()?;
      let _ = setup_conf_and_ndata(&args, false)?;
      unsafe {
         naevc::gettext_setLanguage(naevc::conf.language); /* now that we can find translations */
      }
      return pluginmgr_gui::open();
   }

   match naevmain(&mode, &args) {
      Ok(_) => Ok(()),
      // A script runs without anyone to read a message box.
      Err(e) if mode.script() => Err(e),
      Err(e) => {
         sdl::messagebox::show_simple_message_box(
            sdl::messagebox::MessageBoxFlag::ERROR,
            gettext("Naev Critical Error"),
            &format!(
               "{}:\n{e}",
               gettext("Naev Failed to start due to a critical error")
            ),
            None,
         )?;
         Err(e)
      }
   }
}

fn setup_logging() -> Result<()> {
   // Begin logging infrastructure.
   nlog::init().unwrap_or_else(|e| {
      warn_err!(e);
   });
   // Logs a backtrace without RUST_BACKTRACE, and into the log file players send.
   std::panic::set_hook(Box::new(|info| warn!("{info}")));

   // Start up PHYSFS. TODO move to ndata workspace.
   unsafe {
      let argv0 = CString::new(env::ENV.argv0.clone()).unwrap();
      if !naevc::SDL_PhysFS_Init(argv0.as_ptr() as *const c_char) {
         let err = ndata::physfs::error_as_io_error("SDL_PhysFS_init");
         return Err(Error::new(err));
      }
      naevc::PHYSFS_permitSymbolicLinks(1);
   }

   // Set up locales.
   linebreak::init();
   gettext::init();
   Ok(())
}

fn setup_conf_and_ndata(
   args: &[String],
   script: bool,
) -> Result<(PathBuf, Option<nlog::WorkerGuard>)> {
   unsafe {
      naevc::conf_setDefaults(); /* set the default config values. */
      /*
       * Attempts to load the data path from datapath.lua
       * At this early point in the load process, the binary path
       * is the only place likely to be checked.
       */
      naevc::conf_loadConfigPath();
   }

   if unsafe { naevc::conf.datapath.is_null() }
      && let Err(e) = ndata::cwrap::migrate_pref()
   {
      warn_err!(e);
   }

   // Set up the configuration
   let conf_file_path = {
      let pref = ndata::pref_dir();
      fs::create_dir_all(pref)?;
      pref.join("conf.lua")
   };

   // Load up the argv and argc for the C main.
   let mut cargs = vec![];
   for a in args {
      cargs.push(CString::new(a.as_str()).unwrap())
   }
   let mut argv = cargs.into_iter().map(|s| s.into_raw()).collect::<Vec<_>>();
   argv.shrink_to_fit();

   unsafe {
      let cconf_file_path = CString::new(conf_file_path.to_string_lossy().to_string()).unwrap();
      naevc::conf_loadConfig(cconf_file_path.as_ptr()); /* Lua to parse the configuration file */
      // A script's defaults sit between the configuration and the command line, so options can
      // still change them for the run.
      if script {
         naevc::conf_setScriptDefaults();
      }
      naevc::conf_parseCLI(argv.len() as c_int, argv.as_mut_ptr()); /* parse CLI arguments */
   }

   // Load the data and plugins.
   let guard = ndata::setup()?;

   // Create some useful cache stuff once
   if let Err(e) = fs::create_dir_all(ndata::cache_dir().join("collisions/")) {
      warn_err!(e);
   }

   Ok((conf_file_path, guard))
}

fn naevmain(mode: &Mode, args: &[String]) -> Result<()> {
   // Workarounds
   if cfg!(target_os = "linux") {
      // Set AMD_DEBUG environment variable before initializing OpenGL to
      // workaround driver bug. TODO remove around 0.14.0 or when fixed (maybe changing
      // backend?).
      unsafe {
         std::env::set_var("AMD_DEBUG", "nooptvariant");
      }
   }

   // Start logging stuff.
   setup_logging()?;

   // Initialize SDL.
   if let Err(e) = sdl::set_app_metadata(
      Some("Naev"),
      Some(&nlog::version::VERSION_HUMAN),
      Some("org.naev.Naev"),
   ) {
      warn_err!(e);
   }
   for (p, v) in [
      (
         sdl::properties::names::APP_METADATA_URL_STRING,
         "https://naev.org",
      ),
      (
         sdl::properties::names::APP_METADATA_CREATOR_STRING,
         "Naev DevTeam",
      ),
      (sdl::properties::names::APP_METADATA_TYPE_STRING, "game"),
   ] {
      if let Err(e) = sdl::set_app_metadata_property(&p, Some(v)) {
         warn_err!(e);
      }
   }
   // A script reads no events, so SDL mustn't turn Ctrl+C and SIGTERM into quit events.
   if mode.script() {
      sdl::hint::set("SDL_NO_SIGNAL_HANDLERS", "1");
   }
   let sdlctx = sdl::init()?;
   let start = std::time::Instant::now();

   unsafe {
      naevc::threadpool_init();
      naevc::debug_sigInit();
   }

   if cfg!(unix) {
      // Set window class and name.
      unsafe {
         std::env::set_var("SDL_VIDEO_X11_WMCLASS", naev_core::APPNAME);
      }
   }

   let sdlvid = sdlctx.video()?;
   unsafe {
      naevc::nxml_init(); /* We'll be parsing XML. */
      naevc::input_init(); /* input has to be initialized for config to work. */
   }

   let (conf_file_path, guard) = setup_conf_and_ndata(args, mode.script())?;

   // Print the version after logging is working
   info!("{}", *nlog::version::VERSION_HUMAN);
   if cfg!(target_os = "linux") {
      match env::ENV.is_appimage {
         true => {
            info!("AppImage detected. Running from: {}", env::ENV.appdir)
         }
         false => debug!("AppImage not detected."),
      }
   }

   // A script exits before the game would clear the marker, and nobody is there to answer the
   // prompt it leads to.
   if !mode.script() && ndata::physfs::exists(STARTUP_CRASH_FILE) {
      let plugins = match pluginmgr::local_plugins_dir() {
         Ok(path) => match pluginmgr::discover_local_plugins(path) {
            Ok(mut local) => {
               local.retain(|p| !p.disabled);
               local
            }
            Err(e) => {
               warn_err!(e);
               Vec::new()
            }
         },
         Err(e) => {
            warn_err!(e);
            Vec::new()
         }
      };
      if !plugins.is_empty() {
         use sdl::messagebox::{ButtonData, ClickedButton, MessageBoxButtonFlag};
         let mut pluginlist = String::new();
         for p in &plugins {
            pluginlist.push_str(&format!("\n * {} [v{}]", p.name, p.version));
         }
         match sdl::messagebox::show_message_box(
            sdl::messagebox::MessageBoxFlag::WARNING,
            &[
               ButtonData{
                  flags: MessageBoxButtonFlag::RETURNKEY_DEFAULT,
                  button_id: 0,
                  text: gettext("Disable all plugins"),
               },
               ButtonData{
                  flags: MessageBoxButtonFlag::ESCAPEKEY_DEFAULT,
                  button_id: 1,
                  text: gettext("Load normally"),
               },
            ],
            gettext("Naev Failed to Load"),
            &formatx!( "{}{}", gettext("Naev failed to load last launch most likely due to a plugin incompatibility. Do you wish to disable all plugins?\nCurrent plugins are listed below:"), pluginlist ).unwrap_or("Naev failed to load last launch most likely due to a plugin incompatibility. Do you wish to disable all plugins?".to_string()),
            None,
            None,
         ) {
            Ok( ClickedButton::CustomButton(b) ) => {
               if b.button_id==0 {
                  for p in &plugins {
                     if let Err(e) = p.disable(true) {
                        warn_err!(e);
                     }
                  }
               }
            },
            Ok( _ ) => (),
            Err(e) => {
               warn_err!(e)
            },
         }
      }
   }
   if !mode.script() {
      let _ = ndata::physfs::File::open(STARTUP_CRASH_FILE, ndata::physfs::Mode::Write);
   }

   // Plugin initialization before checking the data for consistency
   plugin::mount()?;
   // Constants should be loaded as soon as possible, which is just after ndata + plugins are set up
   std::sync::LazyLock::force(&naev_core::constants::CTS);
   ndata::check_version()?;

   unsafe {
      // Set up I/O.
      naevc::gettext_setLanguage(naevc::conf.language); /* now that we can find translations */
   }
   let conf_file_path_str = conf_file_path.display();
   infox!(gettext("Loaded configuration: {}"), conf_file_path_str);
   let mut buf = String::from(gettext("Read locations, searched in order:"));
   let search_path = ndata::physfs::search_path()?;
   buf.push_str("\n   ");
   buf.push_str(&search_path.join("\n   "));
   info!("{buf}");

   /* Logging the cache path is noisy, noisy is good at the DEBUG level. */
   let write_dir = ndata::physfs::get_write_dir();
   let write_loc = write_dir.display();
   infox!(gettext("Write location: {}\n"), write_loc);

   nlua::init()?;
   //let _lua = nlua::NLua::new()?;

   unsafe {
      /* Enable FPU exceptions. */
      if naevc::conf.fpu_except != 0 {
         naevc::debug_enableFPUExcept();
      }
   }

   info!(" {}\n", naev_core::start::START.name.to_string_lossy());

   {
      let compiled = semver::Version::new(
         naevc::SDL_MAJOR_VERSION.into(),
         naevc::SDL_MINOR_VERSION.into(),
         naevc::SDL_MICRO_VERSION.into(),
      );
      let linked = {
         let linked = sdl::version::version();
         semver::Version::new(
            linked.major.into(),
            linked.minor.into(),
            linked.patch.into(),
         )
      };
      debugx!(gettext("SDL: {} [compiled: {}]"), linked, compiled);
      // Patch releases should be compatible.
      if linked.major != compiled.major || linked.minor != compiled.minor {
         if linked > compiled {
            info!("{}", gettext("SDL is newer than compiled version"));
         } else if linked < compiled {
            warn!("{}", gettext("SDL is older than compiled version."));
         }
      }
   }

   // Set up OpenGL.
   let context = renderer::Context::new(sdlvid, mode.script())?;

   unsafe {
      if naevc::gl_init() != 0 {
         let err = gettext("Initializing video output failed, exiting…");
         warn!("{err}");
         anyhow::bail!(err);
      }

      //Have to set up fonts before rendering anything.
      let font_prefix = naevc::FONT_PATH_PREFIX as *const u8 as *const c_char;
      let font_default_path = gettext(
         "Ubuntu-Regular.otf,NanumBarunGothicBold.ttf,SourceCodePro-Semibold.ttf,IBMPlexSansJP-Medium.otf",
      );
      let font_default_path_c = CString::new(font_default_path).unwrap();
      let font_small_path = gettext(
         "Ubuntu-Regular.otf,NanumBarunGothicBold.ttf,SourceCodePro-Semibold.ttf,IBMPlexSansJP-Medium.otf",
      );
      let font_small_path_c = CString::new(font_small_path).unwrap();
      let font_mono_path =
         gettext("SourceCodePro-Semibold.ttf,D2CodingBold.ttf,IBMPlexSansJP-Medium.otf");
      let font_mono_path_c = CString::new(font_mono_path).unwrap();
      naevc::gl_fontInit(
         &raw mut naevc::gl_defFont,
         font_default_path_c.as_ptr(),
         naevc::conf.font_size_def as c_uint,
         font_prefix,
         0,
      );
      naevc::gl_fontInit(
         &raw mut naevc::gl_smallFont,
         font_small_path_c.as_ptr(),
         naevc::conf.font_size_small as c_uint,
         font_prefix,
         0,
      );
      naevc::gl_fontInit(
         &raw mut naevc::gl_defFontMono,
         font_mono_path_c.as_ptr(),
         naevc::conf.font_size_def as c_uint,
         font_prefix,
         0,
      );

      // Detect size changes that occurred after window creation.
      naevc::naev_resize();
   }

   // Display the initial load screen.
   let load_env = unsafe {
      let env = naevc::loadscreen_load();
      let s = CString::new(gettext("Initializing subsystems…")).unwrap();
      naevc::loadscreen_update(0., s.as_ptr());
      &*(env as *const nlua::LuaEnv)
   };

   // OpenAL
   if audio::init().is_err() {
      warn!("{}", gettext("Problem setting up sound!"));
   }
   unsafe {
      naevc::music_init();
      naevc::music_choose(c"load".as_ptr());
   }

   // Misc Init
   unsafe {
      naevc::fps_setPos(
         15.,
         (naevc::gl_screen.h - 15 - naevc::gl_defFontMono.h) as f64,
      );
   }

   // Load game data
   load_all(&sdlctx, load_env)?;

   unsafe {
      // Detect size changes that occurred during load.
      naevc::naev_resize();

      // Unload load screen.
      naevc::loadscreen_unload();
   }

   if let Mode::Script { path, code, args } = mode {
      // Set up as the main menu does, without a save's changes.
      unsafe {
         if naevc::safelanes_calculated() == 0 {
            naevc::safelanes_recalculate();
         }
         naevc::space_init(naevc::start_system(), 0);
      }
      // The error goes to the log as a warning, which also keeps the log file.
      let ran = run_script(path, code, args).inspect_err(|e| warn_err!(e));
      unsafe {
         naevc::naev_main_cleanup();
      }
      nlog::close_file(guard);
      if ran.is_err() {
         std::process::exit(1);
      }
      return Ok(());
   }

   unsafe {
      // Joystick
      if naevc::conf.joystick_ind >= 0 || !naevc::conf.joystick_nam.is_null() {
         if naevc::joystick_init() != 0 {
            warn!("{}", gettext("Error initializing joystick input"));
         }
         if !naevc::conf.joystick_nam.is_null() {
            if naevc::joystick_use(naevc::joystick_get(naevc::conf.joystick_nam)) != 0 {
               warn!(
                  "{}",
                  gettext("Failure to open any joystick, falling back to default keybinds")
               );
               naevc::input_setDefault(1);
            }
         } else if naevc::conf.joystick_ind >= 0
            && naevc::joystick_use(naevc::conf.joystick_ind) != 0
         {
            warn!(
               "{}",
               gettext("Failure to open any joystick, falling back to default keybinds")
            );
            naevc::input_setDefault(1);
         }
      }

      // Start menu
      naevc::menu_main();

      if naevc::conf.devmode != 0 {
         let elapsed = start.elapsed().as_secs_f32();
         infox!(gettext("Reached main menu in {:.3} s"), elapsed);
      } else {
         info!("{}", gettext("Reached main menu"));
      }
      //NTracingMessageL( _( "Reached main menu" ) );

      // Initializes last_t
      naevc::fps_init();

      // Poll events
      // Flush events otherwise joystick loading can do weird things.
      let mut event_pump = sdlctx.event_pump().unwrap();
      for _ in event_pump.poll_iter() {}

      // Show plugin compatibility.
      naevc::plugin_check();
   }

   unsafe {
      naevc::naev_main_setup();
   }

   // Main loop
   let mut did_loop = false;
   while unsafe { naevc::naev_isQuit() } == 0 {
      unsafe {
         naevc::naev_main_events();
         naevc::main_loop(0);
      }

      // Process clean up messages
      context.execute_messages();

      // Clear startup crash detector file after a single loop to guarantee everything is worknig
      // fine
      if !did_loop {
         if let Err(e) = ndata::physfs::remove_file(STARTUP_CRASH_FILE) {
            warn_err!(e);
         }
         did_loop = true;
      }
   }

   unsafe {
      naevc::conf_saveConfig(naevc::ndata_configFile());
      naevc::naev_main_cleanup();
   }

   nlog::close_file(guard);

   Ok(())
}

/// Runs a Lua script with the game's API and the data loaded. Like Lua's own interpreter, it
/// gives the script `io` for real files, and its arguments in `arg` and `...`.
fn run_script(path: &Path, code: &[u8], args: &[String]) -> Result<()> {
   let lua = &nlua::NLUA;
   let mut env = lua.environment_new("naevlua")?;
   env.load_standard(lua)?;
   // No toolkit: its windows would wait for input behind the hidden window.
   let loaded = unsafe {
      let raw = &mut env as *mut nlua::LuaEnv as *mut naevc::nlua_env;
      naevc::nlua_loadBackground(raw) | naevc::nlua_loadCamera(raw) | naevc::nlua_loadMusic(raw)
   };
   if loaded != 0 {
      anyhow::bail!("unable to load the libraries for the script");
   }

   // The game keeps io out of its environments, but Lua loaded it all the same.
   let libraries: mlua::Table = lua.lua.named_registry_value("_LOADED")?;
   env.set("io", libraries.get::<mlua::Table>("io")?)?;

   let arg = lua.lua.create_table()?;
   arg.raw_set(0, path.to_string_lossy())?;
   for (i, value) in args.iter().enumerate() {
      arg.raw_set(i + 1, value.as_str())?;
   }
   env.set("arg", arg)?;

   let script = (lua.lua.load(code))
      .set_name(format!("@{}", path.display()))
      .into_function()?;
   let args: mlua::Variadic<&str> = args.iter().map(String::as_str).collect();
   // The C side finds the running script's environment here, as it does under nlua_pcall.
   let previous = unsafe { naevc::__NLUA_CURENV };
   unsafe {
      naevc::__NLUA_CURENV = &env as *const nlua::LuaEnv as *const naevc::nlua_env;
   }
   let ran = env.call::<()>(lua, &script, args);
   unsafe {
      naevc::__NLUA_CURENV = previous;
   }
   Ok(ran?)
}

/// Small wrapper to handle loading
struct LoadStage {
   f: Box<dyn Fn() -> Result<()>>,
   msg: &'static str,
}
impl LoadStage {
   /// Loads data from a Rust function
   fn new<F>(msg: &'static str, f: F) -> LoadStage
   where
      F: Fn() -> Result<()> + 'static,
   {
      LoadStage {
         f: Box::new(f),
         msg,
      }
   }

   /// Loads data from a C function that gets wrapped
   fn new_c<F>(msg: &'static str, f: F) -> LoadStage
   where
      F: Fn() -> c_int + 'static,
   {
      LoadStage::new(msg, move || match f() {
         0 => Ok(()),
         _ => anyhow::bail!("Loading error!"),
      })
   }
}

#[instrument(skip_all)]
fn load_all(sdlctx: &sdl::Sdl, env: &nlua::LuaEnv) -> Result<()> {
   unsafe {
      // Misc init stuff
      naevc::render_init();
      naevc::nebu_init();
      naevc::gui_init();
      naevc::toolkit_init();
      naevc::map_init();
      naevc::map_system_init();
      naevc::cond_init();
      naevc::cli_init();
   }

   let stages: Vec<LoadStage> = vec![
      LoadStage::new_c(gettext("Loading Special Effects…"), || unsafe {
         naevc::spfx_load()
      }), /* no dep */
      LoadStage::new_c(gettext("Loading Effects…"), || unsafe {
         naevc::effect_load()
      }), /* no dep */
      LoadStage::new(gettext("Loading Factions…"), faction::load), /* dep for space, missions, AI, commodities */
      LoadStage::new(gettext("Loading Commodities…"), commodity::load), /* dep for asteroids */
      LoadStage::new(gettext("Loading Asteroids…"), asteroid::load), /* dep for systems */
      //LoadStage::new_c(gettext("Loading Commodities…"), || unsafe {
      //   naevc::commodity_load()
      //}), /* no dep */
      LoadStage::new_c(gettext("Loading Outfits…"), || unsafe {
         naevc::outfit_load()
      }), /* dep for ships, factions */
      LoadStage::new_c(gettext("Loading Ships…"), || unsafe {
         naevc::ships_load() + naevc::outfit_loadPost()
      }),
      LoadStage::new_c(gettext("Loading AI…"), || unsafe { naevc::ai_load() }), /* dep for ships, factions */
      LoadStage::new_c(gettext("Loading Techs…"), || unsafe {
         naevc::tech_load()
      }), /* dep for spobs */
      LoadStage::new_c(gettext("Loading the Universe…"), || unsafe {
         naevc::space_load()
      }), /* dep for events / missions */
      LoadStage::new_c(gettext("Loading Events and Missions…"), || unsafe {
         naevc::events_load() + naevc::missions_load()
      }),
      LoadStage::new_c(gettext("Loading UniDiffs…"), || unsafe {
         naevc::diff_init()
      }),
      LoadStage::new_c(gettext("Populating Maps…"), || unsafe {
         naevc::outfit_mapParse()
      }),
      LoadStage::new_c(gettext("Calculating Patrols…"), || unsafe {
         naevc::safelanes_init()
      }),
      // Run Lua and shit
      LoadStage::new(gettext("Finalizing data…"), faction::load_lua),
      LoadStage::new_c(gettext("Finalizing data…"), || unsafe {
         naevc::difficulty_load()
            + naevc::background_init()
            + naevc::map_load()
            + naevc::map_system_load()
            + naevc::space_loadLua()
            + naevc::pilots_init()
            + naevc::weapon_init()
            + naevc::player_init()
      }),
   ];

   // Load one by one in order
   let mut stage: f32 = 0.0;
   let nstages: f32 = stages.len() as f32;
   let mut event_pump = sdlctx.event_pump().unwrap();
   for s in stages {
      loadscreen_update(env, (stage + 1.0) / (nstages + 2.0), s.msg).unwrap_or_else(|err| {
         warn_err!(err.context("loadscreen failed to update!"));
      });
      stage += 1.0;
      (s.f)().unwrap_or_else(|err| {
         warn_err!(err.context("loadscreen update function failed to run!"));
      });

      // Stops the window from going unresponsive
      for _ in event_pump.poll_iter() {}
   }

   loadscreen_update(env, 1.0, gettext("Loading Completed!")).unwrap_or_else(|err| {
      warn_err!(err.context("loadscreen failed to update!"));
   });
   Ok(())
}

#[instrument(skip(env))]
fn loadscreen_update(env: &nlua::LuaEnv, done: f32, msg: &str) -> Result<()> {
   let lua = &nlua::NLUA;
   let update: mlua::Function = env.get("update")?;
   env.call::<()>(lua, &update, (done, msg))?;
   unsafe {
      naevc::naev_doRenderLoadscreen();
   }
   Ok(())
}
