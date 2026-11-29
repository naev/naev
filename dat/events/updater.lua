--[[
<?xml version='1.0' encoding='utf8'?>
<event name="Version Updater">
 <location>load</location>
 <chance>100</chance>
</event>
--]]
--[[
   Small updater to handle moving saves to newer versions.
--]]
local pir = require 'common.pirate'
local tut = require 'common.tutorial'
local vn  = require 'vn'
local fmt = require 'format'
local luatk = require "luatk"
local gauntlet = require 'common.gauntlet'
local poi = require "common.poi"
local fcts = require "factions"
local CTS = require "constants"

local apply_all_ships = require 'scripts.map_all_ships'

-- Runs on saves older than 0.13.0
local function updater0140( did0130, did0120, did0110, did0100, did090 )
   -- OK, so we never marked ships as captured in older versions, so we have to mark them
   -- Have to mark the text as translatable so it grabs it in translated versions too
   for k,s in ipairs(player.ships()) do
      local name = s.name
      if not player.shipvarPeek( "captured", name ) then
         local md = player.shipMetadata(name)
         if md.acquired
            and (string.find( md.acquired, "You captured this ship in the" )
            -- Translator's note, please use the same substring as in the
            -- corresponding capture string so it can be found
            or string.find( md.acquired, p_("save_updater", "You captured this ship in the") )) then
            player.shipvarPush( "captured", true, name )
         end
      end
   end

   local metai = (var.peek("shipai_name") ~= nil)
   local hasbioship = player.pilot():ship():tags().bioship
   for k,v in ipairs(player.ships()) do
      if v.ship:tags().bioship then
         hasbioship = true
         break
      end
   end

   -- Do update tutorial, have to handle older versions here
   vn.clear()
   vn.scene()
   local sai = vn.newCharacter( tut.vn_shipai() )
   vn.transition( tut.shipai.transition )
   if not metai then
      vn.na(_([[Suddenly, a hologram materializes in front of you.]]))
      sai(fmt.f(_([["Hello there {playername}! I'm your Ship AI. Up until now I've been resident in your ship controlling your Autonav and other functionality, but with new updates, I can now materialize and communicate directly with you as a hologram."
They stare at you for a few seconds.
"Say, now that I can see you, you look very familiar. You wouldn't be related my late previous owner? Terrible what happened…"]]),{playername=player.name()}))
      sai(_([["I'm sure you have many questions about the update, but first, would you like to give me a name?"]]))
      vn.label("rename")
      local ainame
      luatk.vn( function ()
         luatk.msgInput( _("Name Ship AI"), _("Please enter a name for your Ship AI"), 50, function( str )
            ainame = str
            if ainame then
               var.push("shipai_name",ainame)
               sai.displayname = ainame -- Can't use rename here

               if tut.specialnames[ string.upper(ainame) ] then
                  vn.jump("specialname")
                  return
               end
               vn.jump("gavename")
               return
            end
            vn.jump("noname")
         end )
      end )
      vn.label("specialname")
      sai( function () return tut.specialnames[ string.upper(ainame) ] end )

      vn.label("noname")
      sai(_([["You haven't given me a name. I will be continued to be called 'Ship AI'. Is that OK?"]]))
      vn.menu{
         {_([["'Ship AI' is fine"]]), "gavename"},
         {_("Rename"), "rename"},
      }

      vn.label("gavename")
      sai( function () return fmt.f(_([["Great! I'll use the name {ainame} from now on. If you want to change it, you can do so from the #oInformation#0 window which you open with {infokey} by clicking on the '#oShip AI#0' button. From there you can also access explanations and change tutorial options."]]),
         {ainame=tut.ainame(), infokey=tut.getKey("info")}) end )
   else
      vn.na(fmt.f(_([[Your ship AI {shipai} materializes before you.]]),
         {shipai=tut.ainame()}))
      sai(_([["It seems like there has been a significant update to the game!
Many of the new features come with small tutorials in form of missions. I will not go over these to not spoil you as they will appear in-game. Let me cover some of the features that you may miss."]]))
   end

   -- 0.9.0 changes
   if did090 then
      sai(fmt.f(_([["With the update, a lot of new mechanics and features have been changed. The largest change includes a revamp of #oElectronic Warfare#0, which now includes a new stealth mechanic. In this new framework, you will be scanned by patrol ships, which means you have to be careful when carrying illegal cargo or outfits. You can activate stealth with {stealthkey} when no ships area nearby."]]),
         {stealthkey=tut.getKey("stealth")}))
   end

   -- 0.10.0 changes
   if did0100 then
      sai(_([["Asteroids have been completely reworked. They no longer explode randomly, and asteroid fields can spawn different types of asteroids. While it is possible to mine them with regular weapons, there are special outfits that will help you mine them and give you access to more rare rewards."]]))
      sai(_([["You may have also noticed that there has been a major change in outfits. Lots of outfits have been removed, added, or renamed, leading to a loss of outfits when updating old save games. Please make sure to take some time inspecting your ships and their equipment before taking off, you don't want to be flying a poorly equipped ship in space!"]]))
      if hasbioship then
         sai(_([["Bioships have also been reworked completely. Similar to the old ships, they gain ranks through experience. However, instead of the ranks being on a per-outfit level, they are now on per-ship levels. Increasing ranks will give you better core outfits and weapons, while also unlocking skill points that you can use to significantly change the functionality and performance of the bioship."]]))
      end
   end

   -- 0.11.0 changes
   if did0110 then
      sai(_([["The universe has also undergone drastic changes to fit the game lore and make it overall a more interesting place. The old Trader's Guild has been revamped as the Space Traders Society and has control of several new systems. All these changes include lots of new events and things to discover which I will not spoil for you."]]))
      sai(_([["The number of slots ships have, and structural slots have been significantly tweaked. Additionally, House Sirius has been reworked completely. They have new weapons and outfits that you will be able to discover. Due to this, you may notice that some of your owned outfits and ship loadouts may have changed."]]))
      sai(fmt.f(_([["Naev now supports plugins! Although there aren't many available yet, we hope that this will increase in the future. If you are interested in creating plugins, please check out the website {website} for more information."]]),
         {website="#bhttps://naev.org#0"}))
      sai(fmt.f(_([["Some settings have been moved to be per-player instead of global. This includes all the autonav settings, which are now accessible from the #oInfo menu#0, which you can open with {infokey}. Autonav has also been rewritten and by default it should be much more useful and is able to use patrol lanes among other things."]]),
         {infokey=tut.getKey("info")}) )
      sai(fmt.f(_([[The 'board' and 'land' keys have been merged into a single one called 'approach'. The 'approach' key defaults to {keybind}, and will first try to board your current target (if applicable), before trying to land on your space target object. Please rebind the key as necessary.]]),
         {keybind=tut.getKey("approach")}))
   end

   -- 0.12.0 changes
   if did0120 then
      if player.chapter()~="0" then
         sai(_([["You will now be able to capture ships that you disable for a price. However, you will need enough free fleet capacity to add the ship to your fleet when you capture it. Good thing that the fleet capacity limits have been significantly increased!"]]))
      end
      sai(fmt.f(_([["The Holo-Archives has also been added as a repository for information on mechanics, ships, outfits, and lore! Not only does it explain in detail many mechanics that you may have missed, but it also helps you find all the ships and outfits you've met in your travels. If that was not enough, there are also in-depth sections of lore explaining things about the universe that grow as you unlock them. You can access the Holo-Archives from the information menu you open with {infokey}."]]),
         {infokey=tut.getKey("info")}))
      sai(_([["Weapon sets have also been simplified significantly. Unless you activate 'advanced' mode, there are no weapon set modes. Instead, now you have 2 additional weapon sets for your primary and secondary weapons. Furthermore, for the weapon set hotkeys, if you hold the key, it activates the outfits while held. However, if you tap it, it'll toggle the outfits from on to off, or off to on, depending on the current state. Additionally, by default, it will automatically try to assign all your active outfits to weapon sets, making the automatic setting much easier to use!"]]))
      sai(_([["Would you like me to reset your weapon sets to be automatically handled?"]]))
      vn.menu{
         {_("Keep current weapon sets"), "ws_cont"},
         {_("Reset weapon sets."), "ws_reset"},
      }

      vn.label("ws_reset")
      vn.func( function ()
         apply_all_ships( function( p )
            p:weapsetAuto()
         end )
      end )
      sai(_([["I've reset all the weapon sets on all your ships. Hopefully they should be easier to use now!"]]))
      vn.jump("ws_done")

      vn.label("ws_cont")
      sai(_([["OK, your weapon sets won't be updated, but if you need to make changes, please modify them from the #oInformation#0 window!"]]))
      vn.jump("ws_done")

      vn.label("ws_done")
   end

   -- 0.13.0 changes
   if did0130 then
      sai(fmt.f(_([["Thanks to new advances in material technology, ships no longer have issues with overheating. However, it is still possible to perform a cooldown with {cooldownkey} or double-tappping {reversekey} to refill weapon ammunition and fighters."]]),
            {cooldownkey=tut.getKey("cooldown"), reversekey=tut.getKey("reverse")}))
      if did0130.update_cores then
         sai(_([["Oh my. It seems like the ship designs changed again. Some ships have got additional secondary core slots, in which you can equip normal cores. However, the core outfits will have different properties depending on whether they are primary or secondary. Similarly, many core outfits have been discontinued, and for ships with more than one core slot, instead of equipping a larger one, you can equip two to get the same effect as before!"]]))
         sai(_([["I have tried to automatically update your ships to be similar to before, but some things may have changed. Make sure you double-check your ships before taking off!"]]))
      end
      if did0130.update_gauntlet then
         if did0130.update_cores then
            sai(_([["Oh, and some of your ships had more than one upgrade from the Crimson Gauntlet which are now mutually exclusive with each other."]]))
         else
            sai(_([["Oh my. It seems like some of your ships had more than one upgrade from the Crimson Gauntlet which are now mutually exclusive with each other."]]))
         end
         sai(fmt.f(_([["Both of the outfits have been removed, and you have been refunded a total of {emblems} for the cost of the outfits. In particular, the following ships have been modified: {ships}"]]),
            {emblems=gauntlet.emblems_str(did0130.gauntlet_refunded), ships=fmt.list(did0130.gauntlet_ships)}))
      end
      sai(_([["This update also provides a significant modernization of the engine and many other features. To list a few: autonav improvements, music doesn't restart as much, multiple backups, logarithmic radar, truly isometric camera, ... I hope you enjoy the update!"]]))
   end

   -- 0.14.0 changes
   -- TODO
   -- Faction reputation is non-linear
   local did0140 = true
   if did0140 then
      sai(_([["Absorption mechanics have been significantly reworked and are no longer percent values, making it much harder for ships to nullify all incoming damage. This has lead to significant tweaks so that penetration plays a more important role."]]))
      sai(_([["Faction reputation has been improved so that independent systems remember local standings, and most factions don't start attacking right away when you reach negative values. Furthermore, reputation increases logarithmically, so it takes slightly more effort to gain reputation the more you have."]]))
      if player.chapter() ~= "0" then
         sai(_([["How ships are captured has been changed to no longer require free flee points, however, you will have to tow the ship back for repairs. Repairs also no longer have to be done immediately on landing, and you can capture more than one ship at once, as long as you can survive towing them."]]))
      end
      sai(fmt.f(_([["Other changes include ships now only start decreasing stress {stress} seconds of not receiving disable damage, accessibility option to disable screen shaking, balancing tweaks, weapon knock back and recoil rework, lots of new content, and much more!"]]), {
         stress = CTS.PILOT_STRESS_RECOVERY_TIME,
      } ))
   end

   if not metai then
      sai(_([["With that said, would you like me to provide small, in-game advice as you do things throughout the game? Some might refer to things you are already familiar with, but it could help you learn new things."]]))
      vn.menu{
         {_("Enable tutorial hints"), "enable"},
         {_("Disable tutorial hints"), "disable"},
      }

      vn.label("enable")
      sai(fmt.f(_([["Great! I'll be giving you short hints as you do things through the game. If you want to change my settings or turn off the hints, please do so from the '#oShip AI#0' button in the #oInformation#0 window you can open with {infokey}. Now, let's go adventuring!"]]),
         {infokey=tut.getKey("info")}))
      vn.done( tut.shipai.transition )

      vn.label("disable")
      vn.func( function ()
         var.push( "tut_disable", true )
      end )
      sai(fmt.f(_([["OK, I will not be giving you any hints. If you want to change my settings, turn on the hints, or get information and advice, please do so from the '#oShip AI#0' button in the #oInformation#0 window you can open with {infokey}. Now, let's go adventuring!"]]),
         {infokey=tut.getKey("info")}))
   else
      sai(fmt.f(_([["And that is all! If you want to brush on game mechanics or get more hints, remember you can get in touch with me directly by clicking the '#oShip AI#0' button in the #oInformation#0 window that you can open with {infokey}. Now, let's go adventuring!"]]),
         {infokey=tut.getKey("info")}))
   end

   vn.done( tut.shipai.transition )
   vn.run()
end

-- Runs on saves older than 0.13.0
local function updater0130( _did0120, _did0110, _did0100, _did090 )
   -- TODO stuff we want to add before the release
   -- 1. Ships autodisabling at low health
   -- 2. More talk on slots
   -- 3. No heat
   -- 4. Detection changes?

   -- Newly added diff
   if player.outfitNum( outfit.get("Racing Trophy (Silver)") ) > 0 then
      diff.apply( "melendez_dome_xy37" )
   end

   -- Lost was set as static before 0.13.0-alpha.9
   if player.evtDone("Welcome to Wild Space") then
      fcts.setKnown( faction.get("Lost"), true )
   end

   -- Mark data matrices known if the player has any
   if poi.data_get_gained() > 0 then
      poi.data_set_known()
   end

   -- Updates if ships have multiple gauntlet intrinsics set
   local update_gauntlet = false
   local gauntlet_refunded = 0
   local gauntlet_ships = {}
   apply_all_ships( function ( plt )
      local GauntletIntrinsics={outfit.get("Gauntlet Deluxe"),outfit.get("Gauntlet Supreme")}
      local count=0
      for _i,o in pairs(GauntletIntrinsics) do
         for _k,v in ipairs( plt:outfitsList("intrinsic") ) do
            if v==o then
               count=count+1
               break
            end
         end
      end
      if count>1 then
         for _i,o in ipairs(GauntletIntrinsics) do
            if plt:outfitRmIntrinsic( o ) then
               print(fmt.f("\t{ship} '{shipname}': {name} refunded for 2500 Crimson Emblems.",{
                  ship=plt:ship():name(),
                  shipname=plt:name(),
                  name=o:name(),
               }))
               -- Cost
               gauntlet.emblems_pay(2500)
               gauntlet_refunded = gauntlet_refunded+2500
               update_gauntlet = true
            end
         end
         table.insert( gauntlet_ships, plt:name() )
      end
   end )

   -- Updates if ships had core outfits replaced
   local cores_cache = naev.cache().save_updater
   local update_cores = cores_cache.split_cores
   if update_cores then
      local function update_ship( plt )
         for oname,i in pairs(cores_cache.split_list) do
            local o = outfit.get(oname)
            local _oname, _osize, oslot = o:slot()
            local osec = o:slotExtra()
            local olist = plt:outfits()
            local hasoutfit = false
            for j,v in ipairs(plt:ship():getSlots()) do
               if v.property == oslot and olist[j] == o then
                  hasoutfit = true
                  break
               end
            end
            if hasoutfit then
               for j,v in ipairs(plt:ship():getSlots()) do
                  if v.property == osec and not olist[j] then
                     -- Add outfit
                     if player.outfitNum(o) > 0 then
                        if plt:outfitAddSlot( o, j, true, false ) then
                           player.outfitRm(o,1)
                        else
                           warn(fmt.f("Failed to add outfit '{outfit}' to player ship '{name}'!", {outfit=o, name=player.pilot():name()}))
                        end
                     end
                  end
               end
            end
         end
      end

      apply_all_ships( update_ship )
   end
   naev.cache().save_updater = {}

   -- Pass as table
   return { update_cores = update_cores, update_gauntlet = update_gauntlet, gauntlet_refunded = gauntlet_refunded, gauntlet_ships = gauntlet_ships }
end

-- Runs on saves older than 0.12.0
local function updater0120( _did0110, _did0100, _did090 )
   -- Have to apply diff to lower pirates if necessary
   if player.chapter()=="0" then
      if not diff.isApplied( "Chapter 0" ) then
         diff.apply( "Chapter 0" )
      end
   else
      diff.remove( "Chapter 0" )
   end

   -- Player may have not met the proteron but have positive standing due to bugs in how the reputation worked
   -- Reset standing to hostile unless player is in proteron system
   local fproteron = faction.get("Proteron")
   if not fproteron:known() or system.cur():faction()~=fproteron then
      fproteron:setReputationGlobal( fproteron:reputationDefault() )
   end
end

-- Runs on saves older than 0.11.0
local function updater0110( _did0100, _did090 )
end

-- Runs on saves older than 0.10.0
local function updater0100( _did090 )
   -- "nelly_met" variable wasn't used in older versions
   if player.misnDone("Helping Nelly Out 1") then
      var.push( "nelly_met", true )
   end

   -- Update mission-variable based items to inventory-based
   local function update_inv( mvar, item )
      local amount = var.peek( mvar )
      if amount then
         player.inventoryAdd( item, amount )
         var.pop( mvar )
      end
   end
   update_inv( "minerva_tokens", N_("Minerva Token") )
   update_inv( "totoran_emblems", N_("Totoran Emblem") )
end

-- Runs on saves older than 0.9.0
local function updater090 ()
   -- Changed how the FLF base diff stuff works
   if diff.isApplied("flf_dead") and diff.isApplied("FLF_base") then
      diff.remove("FLF_base")
   end

   -- Set up pirate faction
   local fpir = faction.get("Pirate")
   local pirmod = fpir:reputationGlobal()
   for k,v in ipairs(pir.factions_clans) do
      local vs = v:reputationGlobal() -- Only get first parameter
      local vsd = v:reputationDefault()
      -- We'll be kind and set the player's pirate standing for the clans
      -- to be positive if the player was doing well with pirates before
      if pirmod > 0 and vs==vsd and not v:isKnown() then
         v:setReputationGlobal( fpir+20 )
      end
   end
   pir.updateStandings() -- Update pirate/marauder

   -- Some previously known factions become unknown
   --faction.get("Traders Guild"):setKnown(false) -- Gone in 0.11.0, replaced with Traders Society
   if not var.peek("disc_collective") then
      fcts.setKnown( faction.get("Collective"), false )
   end
   if not var.peek("disc_proteron") then
      local pro = faction.get("Proteron")
      fcts.setKnown( pro, false )
      pro:setReputationGlobal( pro:reputationDefault() ) -- Hostile by default
   end
   local fflf = faction.get("FLF")
   if var.peek("disc_frontier") or player.misnDone("Deal with the FLF agent") or player.misnDone("Take the Dvaered crew home")  then
      fcts.setKnown( fflf, true )
   else
      fcts.setKnown( fflf, false )
   end
end

function create ()
   local _game_version, save_version = naev.version()
   local didupdate = false

   local did090, did0100, did0110, did0120, did0130
   -- Run on saves older than 0.9.0
   if not save_version or naev.versionTest( save_version, "<0.9.0" ) then
      updater090()
      didupdate = true
      did090 = true
   end
   -- Run on saves older than 0.10.0
   if not save_version or naev.versionTest( save_version, "<0.10.0" ) then
      updater0100( did090 )
      didupdate = true
      did0100 = true
   end
   -- Run on saves older than 0.11.0
   if not save_version or naev.versionTest( save_version, "<0.11.0") then
      updater0110( did0100, did090 )
      didupdate = true
      did0110 = true
   end
   -- Run on saves older than 0.12.0
   if not save_version or naev.versionTest( save_version, "<0.12.0") then
      updater0120( did0110, did0100, did090 )
      didupdate = true
      did0120 = true
   end
   -- Run on saves older than 0.13.0
   if not save_version or naev.versionTest( save_version, "<0.13.0") then
      did0130 = updater0130( did0120, did0110, did0100, did090 )
      didupdate = true
   end
   -- Small bug fixed in 0.13.2 requires updating
   if not save_version or naev.versionTest( save_version, "<0.13.2") then
      -- Bug that cleared FLF known state
      if var.peek("disc_frontier") then
         fcts.setKnown( faction.get("FLF"), true )
      end
   end
   -- Run on saves older than 0.14.0
   if not save_version or naev.versionTest( save_version, "<0.14.0") then
      updater0140( did0130, did0120, did0110, did0100, did090 )
   end

   -- Note that games before 0.10.0 will have lastplayed set days from the unix epoch
   local nc = naev.cache()
   local _local, lastplayed = naev.lastplayed()
   if not nc.oldplay and not didupdate and lastplayed > 30 and lastplayed < 365*30 then
      nc.oldplay = true -- Hack to avoid the player seeing the message every time they load a game without quitting
      vn.clear()
      vn.scene()
      local sai = vn.newCharacter( tut.vn_shipai() )
      vn.transition( tut.shipai.transition )
      vn.na(fmt.f(_([[Your ship AI, {ainame}, materializes in front of you.]]),
         {ainame=tut.ainame()}))
      sai(fmt.f(_([["Welcome back, {player}! My ship logs indicate that you have not played Naev in quite a long time!"]]),
         {player=player.name()}))
      sai(_([["With that said, would you like me to reset the in-game advice as you do things throughout the game? Some might refer to things you are already familiar with, but it could help you learn new things."]]))
      vn.menu{
         {_("Reset and enable tutorial hints"), "enable"},
         {fmt.f(_("Leave as is (hints are {state})"),{state=((tut.isDisabled() and ("#r".._("off").."#0")) or ("#g".._("on").."#0"))}), "asis"},
      }

      vn.label("enable")
      vn.func( function () tut.reset() end )
      sai(fmt.f(_([["Great! I'll be giving you short hints as you do things through the game. If you want to change my settings or turn off the hints, please do so from the '#oShip AI#0' button in the #oInformation#0 window you can open with {infokey}. Now, let's go adventuring!"]]),
         {infokey=tut.getKey("info")}))
      vn.done( tut.shipai.transition )

      vn.label("asis")
      vn.func( function ()
         var.push( "tut_disable", true )
      end )
      sai(fmt.f(_([["OK, I will not be resetting the hints, and leave them as is. If you want to change my settings, turn on the hints, or get information and advice, please do so from the '#oShip AI#0' button in the #oInformation#0 window you can open with {infokey}. Now, let's go adventuring!"]]),{infokey=tut.getKey("info")}))

      vn.done( tut.shipai.transition )
      vn.run()
   end

   -- Done
   evt.finish()
end
