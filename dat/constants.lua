local constants = {
   -- Constants used by the Engine
   PHYSICS_SPEED_DAMP   = 4, -- Was 3 until 0.13.0
   HYPERSPACE_ENTER_MAX = 0.4, -- Maximum distance to add when jumping in (multiplied by velocity)
   HYPERSPACE_ENTER_MIN = 0.3, -- Same as HYPERSPACE_ENTER_MAX, but for minimum distance
   HYPERSPACE_ENGINE_DELAY = 3, -- Time it takes for the engine to start up
   HYPERSPACE_FLY_DELAY = 5, -- Time the ship spends accelerating
   STEALTH_MIN_DIST     = 1000., -- Minimum distance a ship can stealth at (excluding system factors and ship stat modifiers)
   SHIP_MIN_MASS        = 0.5, -- Minimum amount of the ship mass that can reach (was 0 until 0.13.0)
   AUDIO_REF_DISTANCE   = 750, -- Was 500 until 0.13.0, but used inverse model before (now linear)
   AUDIO_MAX_DISTANCE   = 7.5e3, -- Was 25e3 until 0.13.0, but used the inverse model before (now linear)
   EW_JUMP_BONUS_RANGE  = 2500, -- Range from jump at which a stealth bonus is applied
   EW_ASTEROID_DIST     = 7.5e3, -- Range at which an asteroid with hide==1 is detected
   EW_JUMPDETECT_DIST   = 7.5e3, -- Range at which a jump with hide==1 is detected
   EW_SPOBDETECT_DIST   = 20e3, -- Range at which a spob with hide==1 is detected

   -- Time is in three groups: Major > Minor > Increment
   -- Each represents a different unit, such that Major can be Cycles or Years,
   -- while Minor can be Periods or Days, and finally Increment could be seconds or hours.
   TIMEDATE_MINOR_IN_MAJOR = 5000, -- Number of minor increments in a major time unit
   TIMEDATE_INCREMENT_IN_MINOR = 10000, -- Number of increments per minor time unit
   TIMEDATE_INCREMENTS_PER_SECOND = 30, -- How many increments increase per REAL TIME second.
   TIMEDATE_HYPERSPACE_INCREMENTS = 10000, -- Increments that pass when going through hyperspace
   TIMEDATE_LAND_INCREMENTS = 10000, -- Increments that pass when landing

   -- in real-time seconds
   PILOT_TAKEOFF_DELAY = 1, -- Time the ships take to take off (go from tiny to normal)
   PILOT_LANDING_DELAY = 1, -- Time  the ships take to land (go from normal to disappear)
   PILOT_SHIELD_DOWN_TIME = 5, -- Time shield is down after being knocked down to 0
   PILOT_STRESS_RECOVERY_TIME = 5, -- Time for stress to start recovering after taking disable damage (was 0 before 0.14.0)
   PILOT_DISABLED_ARMOUR= 0.1, -- Armour rate at which the ship is disabled (was 0 before 0.13.0)
   PILOT_HIT_NEUTRALS   = false, -- Stray shots will hit neutral ships
   PILOT_REVERSE_THRUST = 0.4, -- Ratio of normal accel to apply when reversing.

   GATHER_DISTANCE      = 30.0, -- Distance at which the pilot can gather things
   GATHER_SPEED_RATIO   = 0.5, -- Relative ratio of speed necessary to be able to gather

   CAMERA_ANGLE         = math.pi/4, -- Camera angle, math.pi/2 would be overhead, math.pi/4 is isometric

   SELL_SHIP_MODIFIER   = 1, -- Amount of the full price you can get back when selling a ship
   SELL_OUTFIT_MODIFIER = 1, -- Same but for outfits
   WARN_BUY_INTRINSICS  = true, -- Whether to warn the player when they are buying intrinsic outfits
   RADAR_RES_DEFAULT    = 100, -- Default resolution of the GUI radar.

   -- Miscellaneous constants
   PATROL_LANES_LAMBDA  = 8e8, -- Regularization term for patrol lane generation. Was 2e10 until 0.13.0

   -- Constants used by multiple Lua scripts
   BITE_ACCEL_MOD = 390, -- like hades_torch (was 500 before 0.13.0)
   BITE_SPEED_MOD = 110, -- like adrenal_glands_ii (was 80 before 0.13.0)
}

local cts_list = {}
for k,v in ipairs(file.enumerate( "constants")) do
   local cts = require("constants."..string.gsub(v,".lua",""))()
   cts.priority = cts.priority or 5
   table.insert( cts_list, cts )
end
table.sort( cts_list, function( a, b )
   return a.priority > b.priority
end )
for k,cts in ipairs(cts_list) do
   constants = tmerge( constants, cts )
end

return constants
