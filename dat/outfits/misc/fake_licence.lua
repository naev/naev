notactive = true -- Doesn't become active

local fmt = require "format"
local vntk = require "vntk"

local PRICE

function onload( o )
   PRICE = o:price()
end

function descextra ()
   return "#b".._("By purchasing this license, you will reset your reputation with all independent governments to 0.").."#0"
end

local function canbuy ()
   if player.credits() < PRICE then
      return string.format(_( "You need %s more." ), PRICE-player.credits() )
   end
   local fct = faction.get("Independent")
   for k,sys in ipairs(system.getAll()) do
      if sys:reputation( fct ) < 0 then
         return true
      end
   end
   return _("You are not in need of a fake license.")
end

function price( _q )
   -- Don't colour the price text if have money
   local credits = fmt.credits(PRICE)
   if player.credits() >= PRICE then
      credits = "#0"..credits
   end
   return credits, canbuy(), false
end

function buy( _q )
   local nobuy = canbuy()
   if nobuy~=true then
      return false, nobuy
   end
   player.pay( -PRICE )
   faction.get("Independent"):setReputationGlobal( 0 )
   vntk.msg(_("New You"), _([[With your newly acquired identity, you have cleared your record with all independent governments.]]))
   return true, 0 -- Doesn't actually get added
end

function sell( _q )
   return false, _("You can not sell this outfit.")
end
