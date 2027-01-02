# BlackOps3Patch

BlackOps3Patch makes online play safer. It blocks harmful data that other players, servers and mods
can send to your game, and fixes known crashes. It is free, and works with the Steam version of the
game on Windows and Linux (Steam Deck included).

BlackOps3Patch is in active development. If something goes wrong, see
[Something went wrong?](#something-went-wrong).

## Before you start

- **Everyone you play with needs BlackOps3Patch too**, on the same version of the patch and of the
  game. Players without it cannot join you, and you cannot join them.
- **Supported game version: September 2026** (exe from Steam build 24784313), the one Steam installs
  now. The installer checks yours. If the game updates before the patch does, the patch says so and
  stays off. You can still play, but unprotected.
- Download the installer from this page's **Releases**: `BlackOps3Patch.exe` for Windows,
  `BlackOps3Patch` for Linux. The Linux one needs WebKitGTK 2.44 or later, which Ubuntu 24.04 and
  later have.

## Install on Windows

Close the game, then open the installer. It is not signed, so Windows may say "Windows protected your
PC". If you downloaded it from this page, click **More info**, then **Run anyway**.

**1. Game folder.** The installer looks for the game itself. If it says "Not found", click
**Browse...**, choose the folder holding `BlackOps3.exe`, then **Continue**.

![Step 1: the game folder](docs/images/setup-1-game-folder.png)

**2. Your settings.** Type the name other players see. The rest can wait. Click **Continue**.

![Step 2: your settings](docs/images/setup-2-your-settings.png)

**3. Install.** Click **Install BlackOps3Patch**. If Windows asks for administrator rights, say
yes: that is normal when the game is in Program Files. The installer then reopens and asks you to
confirm the folder. If it says your settings were not kept, set your name and password on the
**Basic** tab afterwards.

![Step 3: install the patch](docs/images/setup-3-install.png)

When it says "The patch is installed.", click **Done**.

![The patch is installed](docs/images/setup-4-done.png)

Start the game as usual, from Steam or with **Play**. You do not need to open the installer before
each game.

## Install on Linux and Steam Deck

Make `BlackOps3Patch` executable (in its file properties, or `chmod +x BlackOps3Patch`), open it and
follow the same three steps. Then add one Steam setting; without it the patch does not load:

1. When the patch is installed, click **Copy** next to "Steam launch options" (also on the
   **Advanced** tab later).
2. In Steam, right-click the game and choose **Properties**.
3. Paste into **Launch options**: `WINEDLLOVERRIDES="dsound=n,b" %command%`

![The launch option to copy](docs/images/linux-launch-option.png)

**Steam Deck:** do this in Desktop Mode. SteamOS may lack WebKitGTK, which the installer needs. If
the installer does not open, [install without it](#installing-without-the-installer).

## Playing online

- **Network password (optional).** To play only with your group, everyone sets the same password.
  Capital letters matter, and short passwords are easy to guess. **Generate** makes one, **Copy**
  copies it so you can share it.
- **Voice chat** is off: you hear no other players. To hear them, turn on **Hear voice chat** on the
  **Advanced** tab and restart the game.
- **Dedicated servers** run the unpatched game. The patch is built to let you join one with the
  `connect` console command and keep every protection except the check that the other side has the
  patch. This has not been tested yet. Turn this off with **Dedicated servers** on the **Advanced** tab.
- **Mods and maps** can run programs on your PC, and the patch does not make them safe. Only join
  modded lobbies you trust.

If you cannot join a lobby:

| Message | What to do |
|---|---|
| "Could not join: lobby password does not match." | Type the host's password. |
| "Could not join: this lobby needs a password." | Ask the host for it and set it. |
| "Could not join: this lobby has no password; clear yours." | Empty your password box. |
| "Could not join: too many attempts. Wait a moment and try again." | Wait a moment, then try again. |
| "Could not join: authentication with the host failed." | Check that you both have the same version of the patch and the same lobby password. |
| "Online play is blocked this session." | Part of the patch failed to start, so it keeps other players out. Restart the game. Campaign, offline and split-screen still work. |

## Changing settings

Open the installer. The **Basic** tab shows whether the last game start was protected, and holds
your settings.

![The Basic tab](docs/images/basic-tab.png)

- **Player name**: what other players see, up to 15 characters (accented letters count as more).
- **Network password**: see [Playing online](#playing-online).
- **Friends only** (on by default): for playing with your Steam friends. Players they or others in
  your lobby bring can join too. Set a network password to choose exactly who can join.
- **Privacy mode**: only Steam friends can see your lobby or invite you.
- **Auto-install mods**: installs a Workshop mod when a lobby needs it.

Changes save at once, and most reach a running game within a second. **Hear voice chat** needs a game
restart. The **Labs** tab holds new checks that are not finished yet and may cause problems.

## Uninstalling

Close the game, open the installer and click **Uninstall** on the **Advanced** tab. This removes the
patch, your settings and its logs, and puts back a `dsound.dll` it moved aside when it was installed.
It does not touch the game's own files. On Linux, also remove the Steam launch option.

![The Uninstall button](docs/images/advanced-uninstall.png)

## Something went wrong?

Close the game and click **Repair** on the **Advanced** tab. If that does not help, send a report:

1. On the **Advanced** tab, turn on **Debug log**.
2. Play until the problem happens, then close the game.
3. Click **Copy diagnostics** and paste it into your report.
4. Attach `blackops3patch.log`, and `crash.log` if it exists (**Open** next to each).
5. Turn **Debug log** off again, as it can slow the game.

![The Debugging section](docs/images/advanced-debugging.png)

The patch does not log your player name, Steam ID, password, IP address or full folder paths. The logs can
name the mods and maps you play. Never send `blackops3patch.conf`: it holds your password.

Found a security problem? Please report it privately: see [SECURITY.md](SECURITY.md).

## Installing without the installer

Download the zip that holds the two DLLs. Close the game and copy `blackops3patch.dll` and
`dsound.dll` next to `BlackOps3.exe`. Keep a copy of any `dsound.dll` already there. On Linux, also
add the launch option above.

To remove it, delete both files and the `blackops3patch` folder, then put your old `dsound.dll` back.
If the `blackops3patch` folder holds `dsound.dll.before-blackops3patch`, that is your old one: rename
it to `dsound.dll`.

## Checking your download (optional)

Each release has a `SHA256SUMS` file. Run `Get-FileHash <file>` (Windows PowerShell) or
`sha256sum <file>` (Linux) and compare the result with the line for that file. If they differ, delete
the file.

## Privacy

The patch collects and uploads nothing. The installer goes online only to ask whether a newer version
exists, and only when you turn that on or click **Check now**.

## Licence

Free software under the GNU Affero General Public License, version 3 or later: see
[LICENSE](LICENSE) and [NOTICE](NOTICE). Developers: start at [docs/README.md](docs/README.md).
