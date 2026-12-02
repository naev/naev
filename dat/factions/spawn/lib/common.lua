local fmt = require "format"
local lanes = require 'ai.core.misc.lanes'
local lf = require "love.filesystem"

local scom = {}

local function enemy_nearby( pos, fct )
   for k,v in ipairs(pilot.getEnemies( fct, 3000, pos )) do
      if not v:disabled() and v:faction():areEnemies( fct ) then
         return true
      end
   end
   return false
end

local function valid_spob( s, fct, guerrilla )
   -- No spawning from uninhabited spobs
   if not s:services().inhabited then
      return false
   end
   -- Must not be an enemy
   local sfct = s:faction()
   if fct:areEnemies( sfct ) then
      return false
   end
   -- Must be ally to spawn from restricted spobs
   local t = s:tags()
   if t.restricted and not fct:areAllies( sfct ) then
      return false
   end
   -- Only criminals take off from criminal places
   if not fct:tags().criminal and t.criminal then
      return false
   end
   -- Avoid enemies nearby if spawnining guerrilla style
   if guerrilla and enemy_nearby( s:pos(), fct ) then
      return false
   end
   return true
end

local function valid_jump( j, fct, guerrilla )
   -- Can't use exit only from the other side
   if j:reverse():exitonly() then
      return false
   end
   -- Only guerrilla use hidden jumps
   if j:hidden() and not guerrilla then
      return false
   end
   -- Must have presence on the other side
   local dest = j:dest()
   local pres = dest:presence( fct )
   if pres <= 0 then
      return false
   end
   -- Only come in from "safe" places
   --[[
   local limit = 0
   for k,f in ipairs(fct:enemies()) do
      limit = limit + dest:presence( f ) or 0
   end
   if pres < limit * 0.5 then
      return false
   end
   --]]
   return true
end

local function choose_point( fct, guerrilla )
   local scur = system.cur()
   local candidates = {}
   for k,v in ipairs(scur:spobs()) do
      if valid_spob( v, fct, guerrilla ) then
         table.insert( candidates, v )
      end
   end
   for k,v in ipairs(scur:jumps()) do
      if valid_jump( v, fct, guerrilla ) then
         table.insert( candidates, v )
      end
   end
   -- Nothing found, expand with pretty much anything...
   if #candidates <= 0 then
      for k,v in ipairs(scur:jumps()) do
         if not v:reverse():exitonly() and not v:hidden() then
            table.insert( candidates, v )
         end
      end
   end
   if #candidates <= 0 and guerrilla then
      for k,v in ipairs(scur:jumps()) do
         if not v:reverse():exitonly() then
            table.insert( candidates, v )
         end
      end
   end
   if #candidates <= 0 then
      warn(fmt.f("unable to find spawn point for faction {fct}",{
         fct = fct,
      }))
      return vec2.new()
   end

   candidates = rnd.permutation( candidates )
   return candidates[1]
end

--[[--
   Creates a distribution of ships based on variants and weights.
--]]
function scom.variants( tbl )
   table.sort( tbl, function ( a, b )
      return a.w > b.w
   end )
   local wmax = 0
   for k,v in ipairs(tbl) do
      wmax = wmax+v.w
      if not v.s then
         warn(_("Variant has s==nil!"))
      end
   end
   return function ()
      local r = rnd.rnd()*wmax
      local w = 0
      for k,v in ipairs(tbl) do
         w = w+v.w
         if r <= w then
            return v.s
         end
      end
   end
end

local function _normalize_presence( max )
   local r = system.cur():radius()
   --[[
   -- Strictly speaking this should be quadratic, but I find it's a bit too strong of an effect
   -- No need for math.pi as it cancels out
   local norm = math.pow( 15e3, 2 )
   local area = math.pow( r, 2 )
   return max * area / norm
   --]]
   return max * math.min( 1, r / 15e3 )
end

-- @brief Initializes a faction using the directory system
function scom.initDirectory( dir, faction, params )
   -- Set up directory
   local spawners = {}
   for k,v in ipairs(lf.getDirectoryItems('factions/spawn/'..dir)) do
      local f, priority = require( "factions.spawn."..dir.."."..string.gsub(v,".lua","") )
      table.insert( spawners, { p=priority or 5, f=f } )
   end
   table.sort( spawners, function( a, b )
      return a.p > b.p -- Lower priority gets run later, so it can overwrite
   end )

   if #spawners <= 0 then
      error(_("No spawning script loaded from directory!"))
   end

   -- Create init function (global)
   _G.create = function ( max )
      local spawn = {}
      for k,v in ipairs(spawners) do
         v.f( spawn, max, scom._params )
      end
      -- Transform to old system. TODO replace when done
      local weights = {}
      for k,v in pairs(spawn) do
         if v.w > 0 then
            weights[ v.f ] = v.w
         end
      end
      return scom.init( faction, weights, max, params )
   end
end

--[[
   @brief Initializes the common spawn scheduler framework.
      @tparam Faction fct Faction to initialize for.
      @tparam table weights Weights to use.
      @tparam number max Maximum presence allowed for the current system.
      @tparam table params Custom parameters.
--]]
function scom.init( fct, weights, max, params )
   params = params or {}
   scom._faction     = faction.get(fct)
   scom._weight_table= scom.createSpawnTable( weights )
   scom._max         = _normalize_presence( max )
   scom._spawn_data  = nil
   scom._params      = params
   _G.spawn = scom.spawn_handler -- Global!

   scom.choose()
   return scom.calcNextSpawn( 0 )
end
function scom.spawn_handler( presence, max )
   scom._max = _normalize_presence( max ) -- just in case it changed
   -- Over limit so do a short delay
   if presence > max then
      return 5
   end
   -- Spawn chosen pilots
   local pilots = scom.spawn()
   -- Choose next spawn and time to spawn
   scom.choose()
   -- Case no ship was actually spawned, just create an arbitrary delay
   if #pilots == 0 then
      return 10
   end
   return scom.calcNextSpawn( presence ), pilots
end

-- @brief Calculates when next spawn should occur
function scom.calcNextSpawn( cur )
   local new = scom.presence( scom._spawn_data )
   local max = scom._max

   if cur == 0 then return rnd.rnd(0, 10) end -- Kickstart spawning.

   local stddelay = 10 -- seconds
   local maxdelay = 60 -- seconds. No fleet can ever take more than this to show up.
   local stdfleetsize = 1/4 -- The fraction of "max" that gets the full standard delay. Fleets bigger than this portion of max will have longer delays, fleets smaller, shorter.
   local delayweight = 1 -- A scalar for tweaking the delay differences. A bigger number means bigger differences.
   local percent = (cur + new) / max
   local penaltyweight = 1 -- Further delays fleets that go over the presence limit.
   if percent > 1 then
      penaltyweight = 1 + 10 * (percent - 1)
   end

   local fleetratio = (new/max) / stdfleetsize -- This turns into the base delay multiplier for the next fleet.

   return math.min(stddelay * fleetratio * delayweight * penaltyweight, maxdelay)
end

--[[
   @brief Creates the spawn table based on a weighted spawn function table.
      @param weights Weighted spawn function table to use to generate the spawn table.
      @return The matching spawn table.
--]]
function scom.createSpawnTable( weights )
   -- Create spawn table
   local spawn_table = {}
   local max = 0
   for k,v in pairs(weights) do
      if v > 0 then
         max = max + v
         table.insert( spawn_table, { w = v, func = k } )
      end
   end

   -- Safety check
   if max == 0 then
      error(_("No weight specified"))
   end
   spawn_table._maxw = max

   -- Sort so it's a wee bit faster -- codespell:ignore wee
   table.sort( spawn_table, function( a, b )
      return a.w > b.w
   end )

   -- Job done
   return spawn_table
end

-- @brief Chooses what to spawn
function scom.choose ()
   local r = rnd.rnd() * scom._weight_table._maxw
   local m = 0
   for _k,v in ipairs( scom._weight_table ) do
      m = m + v.w
      if r <= m then
         scom._spawn_data = v.func()
         return true
      end
   end
   error(_("No spawn function found"))
end

-- @brief Actually spawns the pilots
function scom.spawn( pilots )
   pilots = pilots or scom._spawn_data
   local fct = scom._faction
   local spawned = {}
   local issim = naev.isSimulation()

   local function getprop( a, b )
      if b ~= nil then
         return b
      end
      return a
   end

   -- Get properties prioritizing overwrites
   local patrol    = getprop( scom._params.patrol,    pilots.__patrol )
   local stealth   = getprop( scom._params.stealth,   pilots.__stealth )
   local guerrilla = getprop( scom._params.guerrilla, pilots.__guerilla )
   if stealth then
      guerrilla = true
   end
   local ai        = getprop( scom._params.ai,        pilots.__ai )
   local nofleet   = getprop( scom._params.nofleet,   pilots.__nofleet )
   local formation = getprop( scom._params.formation, pilots.__formation )
   local doscans   = getprop( scom._params.doscans,   pilots.__doscans )

   -- Case no pilots
   if pilots == nil then
      return nil
   end

   -- Useful later
   local _nebu_dens, nebu_vol = system.cur():nebula()

   -- When simulating we try to find good points
   local leader
   local origin
   if issim then
      -- guerrilla should avoid enemies nearby
      if guerrilla then
         local r = system.cur():radius() * 0.8
         local p = rnd.sample_circle( r )
         local m = 3000 -- margin
         local L = lanes.get(fct, "non-friendly")
         for i = 1,20 do -- Just brute force sampling
            local np = lanes.getNonPoint( L, p, r, m )
            if np and #pilot.getEnemies( fct, m, np ) == 0 then
               origin = np
               break
            end
         end
      -- Spawn near patrol points in the system
      elseif patrol then
         local L = lanes.get(fct, "friendly")
         origin = lanes.getPoint( L )
      end
   end
   if not origin then
      origin = choose_point( fct, guerrilla )
   end
   for _k,v in ipairs(pilots) do
      local params = v.params or {}
      params.stealth = params.stealth or stealth
      params.ai = params.ai or ai
      local pfact = params.faction or fct
      if scom._params.preprocess then
         scom._params.preprocess( params )
      end
      local p = pilot.add( v.ship, pfact, origin, params.name, params )
      local mem = p:memory()
      mem.natural = true -- mark that it was spawned naturally and not as part of a mission
      local presence = v.presence
      if not nofleet then
         if leader == nil then
            leader = p
            if formation ~= nil then
               mem.formation = formation
            end
         else
            p:setLeader(leader)
            if #pilots > 1 then
               mem.autoleader = true
            end
         end
      end
      if doscans then
         mem.doscans = true
      end
      if not pfact:known() then
         mem.__name = p:name()
         p:rename(_("Unknown"))
      end
      if scom._params.postprocess then
         scom._params.postprocess( p )
      end
      if params.postprocess then
         params.postprocess( p )
      end
      -- Make sure they survive the nebula
      if nebu_vol > 0 then
         local dmg = nebu_vol * (1-p:shipstat("nebu_absorb",true))
         if p:stats().shield_regen <= dmg then
            if leader==p then
               leader = nil
            end
            p:rm()
            p = nil
         end
      end

      -- Add pilot as spawned
      if p ~= nil then
         table.insert( spawned, { pilot=p, presence=presence } )
      end
   end

   return spawned
end

-- @brief Probabilistically adds a table of pilots
function scom.doTable( pilots, tbl )
   local r = rnd.rnd()
   local lw = 0
   for k,t in ipairs(tbl) do
      local w = t.w or 1
      if w <= lw then
         warn(fmt.f(_("Invalid table for doTable! Weight have to be monotonically incremental and represent threshold for spawning the group.")))
      end
      if r <= w then
         for i,p in ipairs(t) do
            scom.addPilot( pilots, p )
         end
         return pilots
      end
      lw = w
   end
   return pilots
end

-- @brief adds a pilot to the table
function scom.addPilot( pilots, s, params )
   if type(s)=="function" then
      s = s()
   end
   local presence = s:points()
   table.insert(pilots, { ship=s, presence=presence, params=params })
   pilots.__presence = (pilots.__presence or 0) + presence
end

-- @brief Gets the presence value of a group of pilots
function scom.presence( pilots )
   return (pilots and pilots.__presence) or 0
end

return scom
