--[[
<?xml version='1.0' encoding='utf8'?>
<event name="Astra Vigilis Terminal">
 <location>land</location>
 <chance>100</chance>
 <faction>Traders Society</faction>
 <cond>
   player.misnDone("Join Astra Vigilis")
 </cond>
</event>
--]]
--local trader = require "common.trader"
local fmt = require "format"
local vn = require "vn"

-- TODO use Astra Vigilis logo instead
local TERMINAL = "minerva_terminal"
local DIFFICULTY = "bounty_difficulty"

local function get_difficulty ()
   return var.peek( "bounty_difficulty" ) or N_("Unspecified")
end

function create ()
   evt.npcAdd( "approach", _("Astra Vigilis Terminal"), TERMINAL, _("A terminal to access the Astra Vigilis databases.") )
   hook.enter("enter")
end

function enter ()
   evt.finish(false)
end

function approach ()
   local terminal = vn.Character.new( _("Astra Vigilis Terminal"), {
      image = TERMINAL,
   } )

   vn.clear()
   vn.scene()
   vn.newCharacter( terminal )
   vn.transition()

   vn.label("menu_prompt")
   vn.na(_([[You access a secure Astra Vigilis terminal and enter your login information.

What do you want to do?]]))
   vn.label("menu")
   vn.menu{
      --{ _("Special Bounties"), "special" },
      { _("Modify Bounty Difficulty"), "difficulty" },
      { _("Leave."), "leave" },
   }

   -- List of difficulties
   local DIFFICULTIES = {
      N_("Extreme"),
      N_("Challenging"),
      N_("Hard"),
      N_("Medium"),
      N_("Easy"),
      N_("Unspecified"),
   }

   vn.label("difficulty")
   vn.na( function ()
      local list = ""
      for k,v in ipairs(DIFFICULTIES) do
         local difficulty
         if v==N_("Unspecified") then
            difficulty = _("Unspecified (whatever is available)")
         else
            difficulty = _(v)
         end
         list = list..fmt.f(_("{k}. {v}"), {
            k = k,
            v = difficulty,
         } ).."\n"
      end

      -- TODO don't have them all available at the start
      return fmt.f(_([[Current bounty difficulty is {difficulty}. Rewards scale with difficulty. What difficulty do you want your bounties?

{list}]]), {
         list = list,
         difficulty = "#b".._(get_difficulty()).."#0",
      } )
   end )
   vn.menu( function ()
      local opts = {
         { _("Nevermind."), "menu_prompt" },
      }
      local cur = get_difficulty()
      for k,v in ipairs(DIFFICULTIES) do
         if v ~= cur then
            table.insert( opts, 1, {v, {k,v}} )
         end
      end
      return opts
   end, function ( opt )
      if type(opt)=="string" then
         return vn.jump(opt)
      end
      if opt[2]==N_("Unspecified") then
         var.pop( DIFFICULTY )
      else
         var.push( DIFFICULTY, opt[2] )
      end
      vn.jump("difficulty_changed")
   end)

   vn.label("difficulty_changed")
   vn.na( function ()
      local cur = get_difficulty()
      return fmt.f(_([[Bounty difficulty set to {difficulty}.

What do you want to do?]]), {
         difficulty = "#b"..cur.."#0",
      } )
   end )
   vn.jump("menu")

   vn.label("leave")
   vn.run()
end
