# Running Scripts

Naev can run a Lua script with the game's API instead of starting the game.
It loads all the data as it would for a game, runs the script and exits, so a script can read anything the game knows about ships, outfits, space objects, systems, factions and the naevpedia.
This is handy to check data, gather statistics or export them for other tools.

```sh
naev [options] --lua script.lua [arguments]
```

Options before `--lua` go to the game, such as `-d` to add a data folder, and everything after the script's path goes to the script.
`--lua=script.lua` works too.

From a source tree, `cargo xtask run --debugger none -- --lua script.lua` builds the game and its data first.
Without `--debugger none`, xtask runs the game under gdb when it's installed, which hides the script's exit status.

## What a Script Gets

The script gets the game's usual libraries, except the toolkit, whose windows can't show.
It also gets two things from Lua's own interpreter:

* `io`, to read and write files, which the game's other scripts can't.
* Its arguments, in `arg` with its own path at `arg[0]`, and in `...`.

`os` is the game's own small stand-in, without `exit`, `time` or `date`, and its `getenv` only returns a placeholder.
`require`, `dofile` and `loadfile` read from the game's data, not from the script's folder, so a script split over several files needs that folder added with `-d`.

The naevpedia can be read too:

```lua
local naevpedia = require "naevpedia"
for _, page in ipairs(naevpedia.entries()) do
   local ok, markdown = naevpedia.markdown(page.name)
end
```

`naevpedia.entries()` lists every page with its title and whether it shows right now, and `naevpedia.markdown(name)` gives a page's Markdown with its Lua run.
Pages run in a copy of the script's globals, so keep the script's own variables local.

## How It Differs From a Game

* There is no player. `player` functions that need one return nothing, so pages that check the player's fleet or missions fail or leave those parts out. Space objects, systems, ships and outfits aren't known yet, and factions are known if their data says so.
* The configuration and plugins are used as in a game, but the configuration is never saved.
* The game runs in English and without sound, whatever the configuration says, so the output doesn't change with the machine. Options before `--lua` can still change both for the run, such as `--language de` or `--sound`.
* The window stays hidden. The game still needs OpenGL 3.3, so on a server without a display, run it with `SDL_VIDEO_DRIVER=offscreen` and Mesa's software renderer.
* `print` writes to standard output and `warn` to standard error, both with the log's level prefix, and both also go to the log file. The game deletes that file unless something warned, so output meant for other tools is best written to a file.
* An error in the script is logged as a warning and exits with status 1. Ctrl+C stops the script.

## Example

This writes every ship's name and class to the file named on the command line:

```lua
local out = assert(io.open(arg[1], "w"))
for _, s in ipairs(ship.getAll()) do
   out:write(s:name(), "\t", s:classDisplay(), "\n")
end
out:close()
```
