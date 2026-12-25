use crate::commodity::CommodityRef;
use crate::hook::HookParam;
use crate::pilot;
use crate::player;
use formatx::formatx;
use gettext::{gettext, ngettext};
use helpers::ReferenceC;
use naev_core::constants::CTS;
use nalgebra::Vector2;
use nlog::{warn, warn_err};
use portable_atomic::AtomicF64;
use slotmap::{Key, KeyData, SlotMap};
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex};
use tracing::instrument;

/// Time between noscoop messages
const NOSCOOP_MESSAGE_DELAY: f64 = 2.0;
/// Message timer
static NOSCOOP_MESSAGE_TIMER: AtomicF64 = AtomicF64::new(0.0);
/// Time before it can be picked up
const SCOOP_DELAY: f64 = 3.0;

#[derive(Debug)]
/// Represents somethnig floating in space that can be gathered
pub struct Gatherable {
   /// Commodity that is picked up
   commodity: CommodityRef,
   /// Position
   pos: Vector2<f64>,
   /// Velocity
   vel: Vector2<f64>,
   /// Time to live, will disappear when it's over
   ttl: f64,
   /// Elapsed time
   elapsed: f64,
   /// Amount that gets picked up
   quantity: i32,
   /// Whether or not only the player can gather it
   player_only: bool,
   // TODO change graphic handling
   sx: i32,
   sy: i32,
}
impl Gatherable {
   pub fn add(
      commodity: CommodityRef,
      pos: Vector2<f64>,
      vel: Vector2<f64>,
      ttl: f64,
      quantity: i32,
      player_only: bool,
   ) -> GatherableRef {
      let g = Gatherable::new(commodity, pos, vel, ttl, quantity, player_only);
      GATHERABLES.lock().unwrap().data.insert(g)
   }

   fn new(
      commodity: CommodityRef,
      pos: Vector2<f64>,
      vel: Vector2<f64>,
      ttl: f64,
      quantity: i32,
      player_only: bool,
   ) -> Self {
      let ttl = if ttl < 0.0 {
         crate::rng::rng::<f64>() * 10.0 + 50.0
      } else {
         ttl
      };
      // Pick random sprite
      let (sx, sy) = commodity
         .with(|c| {
            c.gfx_space.as_ref().map(|t| {
               (
                  crate::rng::range(0..t.sx as i32),
                  crate::rng::range(0..t.sy as i32),
               )
            })
         })
         .ok()
         .flatten()
         .unwrap_or((0, 0));
      Self {
         commodity,
         pos,
         vel,
         ttl,
         elapsed: 0.,
         quantity,
         player_only,
         sx,
         sy,
      }
   }

   fn gather_pilot(&self, p: &mut pilot::PilotWrapper) -> bool {
      let p = unsafe { p.as_mut() };
      let f = |f| p.flags[f as usize] != 0;
      // Must not be dead
      if f(naevc::PILOT_DEAD) || f(naevc::PILOT_DELETE) {
         return false;
      }
      // Must not be hidden or invisible
      if f(naevc::PILOT_HIDE) || f(naevc::PILOT_INVISIBLE) {
         return false;
      }
      // Disabled pilots can pick up stuff
      if f(naevc::PILOT_DISABLED) || f(naevc::PILOT_DISABLED_PERM) {
         return false;
      }

      let isplayer = f(naevc::PILOT_PLAYER);

      let q = unsafe { naevc::pilot_cargoAdd(p, self.commodity.as_ffi(), self.quantity, 0) };
      if q > 0 {
         if isplayer {
            let msg = self.commodity.with(|c| {
               let name = c.name();
               formatx!(
                  ngettext(
                     "{} tonne of {} gathered.",
                     "{} tonnes of {} gathered.",
                     q as u64
                  ),
                  q,
                  name
               )
               .unwrap_or_else(|e| {
                  warn_err!(e);
                  "broken message".to_string()
               })
            });
            match msg {
               Ok(msg) => player::message(&msg),
               Err(e) => warn_err!(e),
            };

            let hparam = [
               HookParam::Commodity(self.commodity),
               HookParam::Number(q as f64),
            ];
            crate::hook::run_param_deferred("gather", &hparam);

            if unsafe { naevc::pilot_cargoFree(p) < 1 } {
               player::message(gettext("Your ship's cargo is full."));
            }
         }

         return true;
      } else if isplayer && NOSCOOP_MESSAGE_TIMER.load(Ordering::Relaxed) > NOSCOOP_MESSAGE_DELAY {
         NOSCOOP_MESSAGE_TIMER.store(0.0, Ordering::Relaxed);
         player::message(gettext(
            "Cannot gather material: no more cargo space available.",
         ));
      }

      false
   }
}

slotmap::new_key_type! {
pub struct GatherableRef;
}
impl GatherableRef {
   pub fn from_ffi(value: i64) -> Self {
      Self(KeyData::from_ffi(value as u64))
   }
}

struct Manager {
   data: SlotMap<GatherableRef, Gatherable>,
   // Boxed so it never moves. An IntList points into itself until it outgrows its inline buffer.
   query: Box<naevc::IntList>,
}
unsafe impl Send for Manager {}
impl Manager {
   fn new() -> Self {
      let mut query = Box::<naevc::IntList>::new_uninit();
      let query = unsafe {
         naevc::il_create(query.as_mut_ptr(), 1);
         query.assume_init()
      };
      Self {
         data: SlotMap::with_key(),
         query,
      }
   }

   fn split_borrow_mut(
      &mut self,
   ) -> (&mut SlotMap<GatherableRef, Gatherable>, &mut naevc::IntList) {
      (&mut self.data, &mut self.query)
   }
}

static GATHERABLES: LazyLock<Mutex<Manager>> = LazyLock::new(|| Mutex::new(Manager::new()));

#[instrument]
pub fn render() {
   let manager = GATHERABLES.lock().unwrap();
   let commodities = crate::commodity::COMMODITIES.read().unwrap();
   for (_, g) in manager.data.iter() {
      if let Some(c) = commodities.get(g.commodity) {
         if let Some(gfx) = &c.gfx_space {
            unsafe {
               naevc::gl_renderSprite(
                  gfx as *const renderer::texture::Texture as *const naevc::glTexture,
                  g.pos.x,
                  g.pos.y,
                  g.sx,
                  g.sy,
                  std::ptr::null(),
               );
            }
         } else {
            warn!(
               "commodity '{}' used in gatherable has no gfx_space!",
               c.name
            );
         }
      } else {
         warn!("commodity '{:?}' not found!", g.commodity);
      }
   }
}

#[instrument]
pub fn update(dt: f64) {
   // TODO fetch_add support, maybe use library?
   let val = NOSCOOP_MESSAGE_TIMER.load(Ordering::SeqCst);
   NOSCOOP_MESSAGE_TIMER.store(val + dt, Ordering::SeqCst);

   let pilot_stack = pilot::get_all_mut();

   let mut manager = GATHERABLES.lock().unwrap();
   let (data, query) = manager.split_borrow_mut();
   data.retain(|_, g| {
      g.ttl -= dt;
      g.elapsed += dt;
      if g.ttl < 0.0 {
         return false;
      }
      g.pos += g.vel * dt;

      // Only allow picking up after a delay
      if g.elapsed < SCOOP_DELAY {
         return true;
      }

      if g.player_only {
         if let Some(mut p) = pilot::player()
            && (p.pos() - g.pos).norm_squared() <= CTS.gather_distance2 as f64
         {
            return !g.gather_pilot(&mut p);
         }
         return true;
      }

      let x = g.pos.x.round() as i32;
      let y = g.pos.y.round() as i32;
      let r = CTS.gather_distance.ceil() as i32;
      let s = unsafe {
         naevc::pilot_collideQueryIL(query, x - r, y - r, x + r, y + r);
         naevc::il_size(query)
      };
      for i in 0..s {
         if let Some(ps) = &mut pilot_stack.get_mut(unsafe { naevc::il_get(query, i, 0) } as usize)
         {
            let p = unsafe { ps.as_mut() };
            if p.flags[naevc::PILOT_CARRIED as usize] != 0 {
               continue;
            }

            if (ps.pos() - g.pos).norm_squared() > CTS.gather_distance2 as f64 {
               continue;
            }

            if (ps.vel() - g.vel).norm_squared()
               > (CTS.gather_speed_ratio as f64 * ps.speed()).powf(2.0)
            {
               continue;
            }

            if g.gather_pilot(ps) {
               return false;
            }
         }
      }

      true
   });
}

use std::ffi::{c_double, c_int};

#[unsafe(no_mangle)]
pub extern "C" fn gatherable_init(
   com: i64,
   pos: *const Vector2<f64>,
   vel: *const Vector2<f64>,
   lifeleng: c_double,
   qtt: c_int,
   player_only: c_int,
) -> i64 {
   let com = CommodityRef::from_ffi(com);
   let g = Gatherable::new(
      com,
      unsafe { *pos },
      unsafe { *vel },
      lifeleng,
      qtt,
      player_only != 0,
   );
   GATHERABLES.lock().unwrap().data.insert(g).as_ffi()
}

#[unsafe(no_mangle)]
pub extern "C" fn gatherable_getClosest(pos: *const Vector2<f64>, rad: f64) -> i64 {
   let pos = unsafe { *pos };
   let gclosest = GATHERABLES
      .lock()
      .unwrap()
      .data
      .iter()
      .map(|(k, v)| (k, (pos - v.pos).norm_squared()))
      .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

   if let Some(g) = gclosest
      && g.1 < rad * rad
   {
      g.0.as_ffi()
   } else {
      GatherableRef::null().as_ffi()
   }
}

#[unsafe(no_mangle)]
pub extern "C" fn gatherable_getPos(
   pos: *mut Vector2<f64>,
   vel: *mut Vector2<f64>,
   id: i64,
) -> c_int {
   let manager = GATHERABLES.lock().unwrap();
   match manager.data.get(GatherableRef::from_ffi(id)) {
      Some(g) => {
         unsafe {
            *pos = g.pos;
            *vel = g.vel;
         }
         1
      }
      None => {
         unsafe {
            *pos = Vector2::default();
            *vel = Vector2::default();
         }
         0
      }
   }
}

#[unsafe(no_mangle)]
pub extern "C" fn gatherable_render() {
   render()
}

#[unsafe(no_mangle)]
pub extern "C" fn gatherable_update(dt: c_double) {
   update(dt)
}

#[unsafe(no_mangle)]
pub extern "C" fn gatherable_free() {
   GATHERABLES.lock().unwrap().data.clear();
}
