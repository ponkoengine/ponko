Coin Dash
=========

A small game made with the Ponko engine (https://github.com/ponkoengine/ponko).
Collect every coin before the clock runs out.

Run it
------
Start `coin_dash` (`coin_dash.exe` on Windows) from this folder or from any
other: it finds its `assets` folder next to the program, wherever you unpacked
it and whatever the current folder is. Keep the `assets` folder beside it.

Controls (change them in Settings, press O or the gamepad's North button)
-----------------------------------------------------------------------
  Move            arrow keys, W A S D, or the left stick
  Confirm         Enter, Space, or South (A / Cross)
  Restart round   R, or West
  Pause           Esc, P, or Start (on the title screen: quit)
  Back to title   Q, or East
  Settings        O, or North

On a touch screen a stick appears at the bottom left and a pause button in
the top right corner (a settings button on the title); a tap confirms.

Languages
---------
English and Arabic: the Language tab in Settings switches between them,
and the choice is saved with the other settings.

Your files
----------
The best time and the settings are saved in your data folder:

  Windows   %APPDATA%\dev.ponko.coin-dash\
  macOS     ~/Library/Application Support/dev.ponko.coin-dash/
  Linux     $XDG_DATA_HOME/dev.ponko.coin-dash/ (or ~/.local/share/dev.ponko.coin-dash/)

Delete that folder to start over. A damaged best time is set aside as
`progress.json.bad`, damaged settings become the defaults, and the game starts. `PONKO_DATA_DIR=/some/folder` keeps the
files in `/some/folder/dev.ponko.coin-dash/` instead.

Check the package
-----------------
  coin_dash --smoke headless [--report report.json]   plays by itself, no window
  coin_dash --smoke window   [--report report.json]   the same, in a real window

Licenses
--------
Coin Dash and the Ponko engine: MIT or Apache-2.0 (LICENSE-MIT, LICENSE-APACHE,
NOTICE). What the game ships: CONTENT-NOTICES.txt. Every library linked into
the program: THIRD-PARTY-NOTICES.txt.
