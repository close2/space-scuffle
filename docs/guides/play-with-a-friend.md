# Playing a match with a friend

One player hosts, the other joins by address. The game asks no outside service and does not talk to your router, so a
friend outside your home needs one setting in the host's router (step 4). Matches run over IPv4 and IPv6 alike.

1. **Both:** get the same version of the game (see "Getting the game" below), start it, and switch off any VPN.
2. **Host:** choose *Host a match*, pick a faction and a map, type your name and leave the port at 7250. Press *Host*,
   and allow the game if the system's firewall asks. The screen *Waiting for a player* shows the address to read out:
   - "In your home network, the other player joins 192.168.1.20:7250": this one. With several, try them in that order.
   - "Only inside the same VPN or virtual network: …": of use only if your friend is in the same VPN.
   - "For a friend outside your home who has IPv6 too, … They join [2001:db8::20]:7250": the long one, for step 4. It is
     there only if this computer has a public IPv6 address. *Copy the IPv6 address* puts it into the clipboard, so that
     you can send it in a message.

   The screen follows when an address changes while you wait, and says so: whoever has the old one needs the new one.
3. **Guest in the same home:** choose *Join a match*, pick a faction, type your name and that address without
   `http://`, and press *Join*. The guest then reads the map and what both play, and waits for the host.
   The **host** reads "Ben wants to play" and presses *Accept*, which loads the match on both sides, or *Decline*.
4. **Guest elsewhere:** there are two ways in, and the host's router needs one setting for either. Take the first if
   both of you have IPv6 (a web search for "test IPv6" tells). Many homes have no IPv4 address of their own any more,
   and then only the first one works.
   - **IPv6:** the host's screen shows the long address in brackets. In the router, allow UDP port 7250 to this computer
     over IPv6. The page is often called "IPv6 firewall", "IPv6 pinhole" or "IPv6 port sharing"; nothing is forwarded.
     If the router asks for the computer's IPv6 address, give it the one the game shows, without the brackets and the
     port. The guest joins the whole of it, brackets and `:7250` included. The address changes from time to time, so
     read it from the screen on the day you play, and check that the router's setting still names it.
   - **IPv4:** the host forwards UDP port 7250 in the router to their own computer. The router's page often calls this
     "port forwarding" and asks for the computer's home address, the one from step 2. The guest then joins the host's
     internet address with `:7250` after it. The router's page shows that address, or a web search for "what is my IP"
     on the host's computer, with the VPN off. If the router's page shows another IPv4 address than the web search, or
     speaks of "DS-Lite" or "CGNAT", this way does not work in that home.

   Somebody in the host's own home joins the home address of step 2 instead: many routers do not lead their internet
   address back inside.
5. **To play again,** each of you presses *Play again* below the result. Whoever is first waits and reads where the
   other one is; the other one reads "… wants to play again". The next match has the same map and factions.
6. **If it does not connect,** the guest reads "Nobody answers at this address" after about 15 seconds, and the host
   "Nobody has asked to join yet" after 30. If both of you pressed *Host*, one cancels and joins instead. Both
   screens name what to check, in this order:
   1. the address the guest typed, and that the host is still waiting;
   2. the firewall of the host's computer, which must let the game in;
   3. outside the host's home, UDP port 7250 in the host's router: forwarded for IPv4, allowed for IPv6.

If the router can do neither, let the other player host. A name in place of the address, as a dynamic name service gives
it, may stand for several addresses: the game asks at up to four of each kind and takes the one that answers.

The *Menu* of a match also sets how it looks, for you alone: the *Bubbles*, and the *Haze behind units* that move (off at
first, pale dust, or coloured).

The game remembers these two, your name, port, the address joined last, your picks and the page of the setup screen in
the file settings.ron; deleting it resets everything. It lies in `~/.config/space-scuffle` (Linux),
`%APPDATA%\space-scuffle` (Windows) or `~/Library/Application Support/space-scuffle` (macOS).

The same folder has the logs of the last five starts, `log-<date>-<time>.txt` (UTC). If something goes wrong, please both
send the newest: it says what the graphics card is, how the match and the line went, and why the game ended. It holds no
user name in paths, no whole internet address and nothing that lets somebody into a match. *Controls* on the first screen
names the file of the running game.

## Getting the game

For Windows, and for a Mac with an Apple chip, GitHub builds the game and keeps it ready to download:

1. Sign in at github.com. A free account is enough; without one there is no download.
2. Open https://github.com/close2/space-scuffle/actions/workflows/client-platforms.yml
3. Click the newest entry with a green check mark that has a list "Artifacts" at the bottom of its page.
4. In that list, click your file (about 860 MB):
   - Windows: `space-scuffle-windows-DATE-VERSION.zip`
   - Mac: `space-scuffle-macos-DATE-VERSION.zip`

A download is kept for 90 days. An Intel Mac cannot run the game from there.

**Same version?** Compare the nine letters and digits at the end of the file name, for example `71785b5c4`. They are
also in the name of the unpacked folder and in the first line of `README.txt` in it. Two files taken from the same
entry are always the same version. With different versions the game may refuse the match.

**First start on Windows.** Right-click the zip file, choose "Extract All", open the new folder and the folder inside
it, and double-click `play` (play.bat). The game is not signed, so Windows may warn: in the blue box "Windows
protected your PC" click "More info", then "Run anyway". With Smart App Control switched on, Windows refuses the game
altogether; `README.txt` says more.

**First start on a Mac.** Unpack the zip file. The game is not signed, so macOS refuses it at first. Where it says
so, press "Done", not "Move to Trash". Open Terminal and type this line, with a space at the end:

```text
xattr -dr com.apple.quarantine
```

Do not press Return yet: drag the unpacked folder into the window first, then press Return, then double-click
`play.command`. A right-click and "Open" no longer gets past the refusal since macOS 15. Nobody has
tried this on a person's Mac yet; `README.txt` says what else there is.

## For whoever has the repository

- **A new version for download:** on GitHub open "Actions", "Client on Windows and macOS", press "Run workflow" for
  `main` with the upload switched on (or `gh workflow run client-platforms.yml`). A run takes about an hour and a
  quarter. Because the repository is public, everybody with a GitHub account can download what it keeps.
- **Linux, or without GitHub:** `python3 tools/package/package.py` (on Windows: `python` in place of `python3`) makes a
  package for the system it runs on and prints where it wrote the zip file. It needs what building the game needs.
  Hand the file over as you would any large file.
- **Playing against a download:** check out the commit named in its file name, then
  `cargo run --release -p client -- --play`.

## Other messages

- "… is still in a match": the host has not left their last match. The guest may simply wait: the host's
  screen offers *Wait for a player* when a guest has left, and then shows who asks.
- "The connection to … is interrupted": the match stands and goes on by itself when the line is back, for up to ten
  minutes. The guest's router may restart and a computer may sleep meanwhile. If the host's router restarts, the host's
  internet address may be another one afterwards. (A further IPv6 address, which computers give themselves from time to
  time, does not interrupt a match: the host's game goes on answering from the one the guest typed, as long as the
  computer keeps it.) A guest who joined by a name need not do anything: the game looks the name up again every 15
  seconds and says so, and goes on once the name stands for the new address. The new number of a host joined by a number
  cannot be found that way: the host tells it by phone or chat (a web
  search for "what is my IP" on the host's computer shows it), and the guest types it into the field that appears after
  half a minute and presses *Look there too* or Enter. The
  same match goes on. A wrong address does no harm: the old one is still asked, and another can be typed. For IPv6, the
  router's setting must name the new address too. Whoever leaves an interrupted match ends it without a winner, and the
  other player should leave too: the game cannot tell them.
- "Your match with … is still going on": your game crashed in the middle of a match. Press *Back into the match*. Your
  game looks for your friend's, fetches what has happened and plays through it, which takes one or two minutes for every
  quarter of an hour of the match; then both play on. It works for the host and for the guest, as long as the friend has
  not left, and for ten minutes. A guest whose host has a new address by now types it above *Back into the match*; a
  name is looked up again by itself. A host who comes back with a new address tells it to the guest, who types it over
  the waiting match. Start the game itself again, and not a new match: *Give it up* ends the old one,
  and your friend's game says so. *Match setup* leaves it waiting while you play against the computer, and *Show it*
  beside *Start* brings you back to it; hosting or joining another match gives it up, and asks first. If you started
  another version of the game than the one you played with, it says so and leaves the way back as it is: start the
  right one. Your control groups and your view come back too, as they stood
  within a second or two of the crash; the selection and the saved views do not. If the match ended before you were
  back, your game says who won and why, as long as your friend's game is still open, whatever it shows (only if you had closed
  the window yourself while the line was down: until your friend hosts or joins the next match). If
  "Nobody has answered yet", check the line: your game looks on until the other one cannot wait any longer, and says how
  long that is at the most. *Cancel* goes back to the offer, with the match as it was. If your friend's game was closed too, the match is over,
  because it lives only while one of the two games stays open. A host whose friend is outside the home needs the same UDP
  port as before; the game opens it by itself. After closing the window yourself there is no way back: that counts as
  leaving.
- "The two games no longer agree": the two computers worked out the match differently, which is a fault of the game and
  not of either player. The match ends for both without a winner. Each game writes a file about it, and the message says
  where: please both send yours, because only the two together show whose computer went wrong. It is the newest file,
  named `desync-….sslog`, in `%LOCALAPPDATA%\space-scuffle\desyncs` (Windows; paste that into the Explorer's address
  bar), `~/Library/Application Support/space-scuffle/desyncs` (Mac; in the Finder: Go, Go to Folder) or
  `~/.local/share/space-scuffle/desyncs` (Linux). It holds both players' names and orders, and no address. Whoever gets
  the files checks out the commit named in the package's file name and runs
  `cargo run --release -p client --example replay_log -- <file>` on each.
- "UDP port 7250 is already in use on this computer": the game is perhaps open twice. Close the other one, or type
  another port; the guest then types that port after the address.
- "The host has another version of the game" or "The host's game data differs from yours": both take the file from the
  same entry on GitHub.
- "This is an IPv6 address": the host has an IPv4 address too, like 192.168.1.20.
