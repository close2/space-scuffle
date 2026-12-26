# Playing a match with a friend

One player hosts, the other joins by address. The game asks no outside service and does not talk to your router, so a
friend outside your home needs one setting in the host's router (step 4).

1. **Both:** start the same newest version of the game. Switch off any VPN.
   - Whoever has the repository makes a package with `python3 tools/package/package.py` (on Windows: `python` in place
     of `python3`). It needs what building the game needs, takes some minutes, and prints where it wrote the archive
     (about 870 MB).
   - A package runs only on the kind of system it was made on: a friend with Windows needs one made on Windows. Hand
     it over as you would any large file. The friend unpacks it and opens `play`; `README.txt` in it says what to do
     when the system warns of an unsigned program.
   - A package and `cargo run --release -p client -- --play` play each other when both are of the same commit.
2. **Host:** choose *Host a match*, pick a faction and a map, type your name and leave the port at 7250. Press *Host*,
   and allow the game if the system's firewall asks. The screen *Waiting for a player* shows the address to read out:
   - "In your home network, the other player joins 192.168.1.20:7250": this one. With several, try them in that order.
   - "Only inside the same VPN or virtual network: …": of use only if your friend is in the same VPN.
3. **Guest in the same home:** choose *Join a match*, pick a faction, type your name and that address without
   `http://`, and press *Join*. The guest then reads the map and what both play, and waits for the host.
   The **host** reads "Ben wants to play" and presses *Accept*, which loads the match on both sides, or *Decline*.
4. **Guest elsewhere:** the host first forwards UDP port 7250 in the router to their own computer. The router's page
   often calls this "port forwarding" and asks for the computer's home address, the one from step 2. The guest then
   joins the host's internet address with `:7250` after it. The router's page shows that address, or a web search for
   "what is my IP" on the host's computer, with the VPN off.
5. **If it does not connect,** the guest reads "Nobody answers at this address" after about 15 seconds, and the host
   "Nobody has asked to join yet" after 30. Both screens name what to check, in this order:
   1. the address the guest typed, and that the host is still waiting;
   2. the firewall of the host's computer, which must let the game in;
   3. outside the host's home, UDP port 7250 in the host's router.

If the router cannot forward ports, let the other player host.

The game remembers your name, port, the address joined last and your picks in the file settings.ron; deleting it resets
everything. It lies in `~/.config/space-scuffle` (Linux), `%APPDATA%\space-scuffle` (Windows) or
`~/Library/Application Support/space-scuffle` (macOS).

## Other messages

- "… is still in a match": the host has not left their last match. The guest may simply wait: the host's
  screen offers *Wait for a player* when a guest has left, and then shows who asks.
- "The connection to … is interrupted": the match stands and goes on by itself when the line is back, for up to ten
  minutes. A router may restart and a computer may sleep meanwhile. A game that crashed or was closed cannot come back
  into its match; then leave, and play a new one. The screen says so when it finds signs of that, such as a friend who
  asks for a new match, but it cannot be sure and leaves the choice to you. Whoever leaves then ends the match without a winner, and the other player
  should leave too: the game cannot tell them.
- "UDP port 7250 is already in use on this computer": the game is perhaps open twice. Close the other one, or type
  another port; the guest then types that port after the address.
- "The host has another version of the game" or "The host's game data differs from yours": both get the newest version.
- "This is an IPv6 address": the host has an IPv4 address too, like 192.168.1.20.
