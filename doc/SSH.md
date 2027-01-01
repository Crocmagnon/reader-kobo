# SSH access

Recent Kobo firmwares carry their own ssh server, off by default (seen on 4.38.23852, on the Sage and the Libra H₂O, and on 4.46.23852, on the Libra Colour). With it, a build can be installed and the logs read without a USB cable. As shipped it lets the first comer in as root and choose the password: reader-kobo's menu turns it on for your own ssh keys only.

The commands below run on the computer, from the repository, in bash or fish. Replace `<ip>` with the e-reader's address.

## Turning it on

The « SSH » entry of the main menu's « System », only there if the firmware has the server, says whether it is on, the address when the Wi-Fi is connected, and how many keys it accepts. It needs your public keys in `.adds/ssh/id.pub`, one per line (one per computer), put there once over USB:

```sh
mkdir -p <mount>/.adds/ssh
cp ~/.ssh/id_ed25519.pub <mount>/.adds/ssh/id.pub
```

« Activer » sets the server up and starts it at once, without restarting the e-reader; it stays on after a restart. If it says « ÉCHEC », the server is off: `info.log` has the details. « Désactiver » stops it, open sessions included, and it stays off. Do not rename `.kobo/ssh-disabled` by hand to turn it on: the server would start without the keys.

With the Wi-Fi on, `ssh root@<ip>` then opens a shell.

Check that nobody gets in without a key; this must answer « Permission denied (publickey) »:

```sh
ssh -o PubkeyAuthentication=no root@<ip>
```

Good to know:

- The server answers only while the e-reader is awake with its Wi-Fi on. Reserve its address in the router to keep it.
- A Kobo firmware update may bring the original configuration back, which lets anyone on the network in as root. Before updating, turn the server off (« Désactiver »); after, turn it on again. If you forget, reader-kobo sets the keys-only configuration again when it starts, closes the open sessions and says « SSH réparé »; if it cannot, it turns the server off and says why. Until then, the e-reader is open.
- To add or remove a key, edit `.adds/ssh/id.pub`, then tap « Désactiver » and « Activer »: only the keys in the file are accepted.
- To turn it off without reader-kobo, rename `.kobo/ssh-enabled` to `ssh-disabled` and restart. To turn it on again, use « Activer », not the file.
- `scp` and `rsync` do not work: the e-reader has neither, nor an sftp server. Use `tar` and `cat` as below.
- The three e-readers tried share the same host key, which comes with the firmware: it does not tell one from another. `ssh root@<ip> cat /mnt/onboard/.kobo/version` does (the last digits are the model: 383 Sage, 384 Libra H₂O, 390 Libra Colour).

## Installing a build

For an e-reader where reader-kobo is already installed.

1. Build: `mise run build` ([build guide](BUILD.md)), which fills `dist/`.
2. Wake the e-reader and turn its Wi-Fi on. reader-kobo may keep running, and you may keep reading.
3. Send the build. This must end with a line that starts with `ready`; if it does not, the installed version is untouched, and the build can be sent again. After interrupting it yourself, wait a minute first:

   ```sh
   contrib/ssh/install-build.sh <ip>
   ```

4. Restart reader-kobo, whenever convenient: the new build runs.

   ```sh
   contrib/ssh/restart.sh <ip>
   ```

   It saves the reading position and the settings, a book open included, and ends with a line that starts with `restarted`. It refuses when the running reader-kobo is too old for it: then, and at any time, tap « Quitter » > « Relancer » in the main menu (« Quit » > « Restart » in such an old version). From Nickel, opening « Reader hub » does the same, and so does the end of a USB share started from reader-kobo.

   Your files in `.adds/reader-kobo` (dictionaries, styles, `config.sh`) are copied when the build is sent. Do not add or change any between sending and restarting: the new build would not have them.
5. Check in `info.log` that the build was taken: `update: switched to dev`, then `dev validated` after 30 seconds. `not switching to dev` says why it was not.

A build that does not start is rolled back automatically. `Settings.toml`, the logs, the dictionaries and your other files are kept, and the previous version stays in `reader-kobo.prev`. Do not update reader-kobo from reader-hub while the script runs: both use `reader-kobo.new`.

A change to `contrib/plato.sh` only runs once you quit to Nickel and open « Reader hub » again: a restart, from the menu or from `restart.sh`, restarts the program only, not this script.

As with an update, the launcher `.adds/reader-kobo-launch.sh` is not replaced. After a change to it, and once the new build runs:

```sh
ssh root@<ip> 'cp /mnt/onboard/.adds/reader-kobo/reader-kobo-launch.sh /mnt/onboard/.adds/ && sync'
```

A build made this way is called `dev`, so reader-kobo may offer the latest release as an update (« màj · »). Refuse it when it is older than the build.

## Driving it

`tools/kobo/drive.py` injects touches and buttons over ssh and reads the screen, to try a build on a real e-reader without its owner in front of it: what the emulator and `tools/e2e` cannot check, such as the Kobo's own code, its screen size or its colours. **Ask the owner before each session.**

```sh
tools/kobo/drive.py <ip> open                             # test book in, and on the screen
tools/kobo/drive.py <ip> run <dir> shot:before            # <dir>/before.png
tools/kobo/drive.py <ip> run <dir> tap:1100,900 shot:next
tools/kobo/drive.py <ip> clean                            # test book out, settings restored
```

One `open`, `clean` or `nickel` runs at a time, and `open` refuses while a build sent by `install-build.sh` waits for its restart. It needs reader-kobo running, [SSH on](#turning-it-on) and Python 3 on the computer. It reads the model in `.kobo/version` and refuses any other than the three. The steps (`hold`, `swipe`, `drag`, two fingers, rotation, page buttons, shell commands) are listed by `drive.py` without arguments. Their coordinates are the pixels of a screenshot of the upright screen.

Rules:

- Never turn pages, highlight or remove in one of the owner's books: positions sync to the other e-readers. Use the test book.
- Always end with `clean`. `open` copies `Settings.toml`, light levels included, to `.adds/pilot-Settings.toml`, and `clean` puts it back and deletes the copy. It holds the reader-hub token: never publish it. Settings changed between `open` and `clean` are lost.
- `open` sets `auto-suspend` to `0.0` and the Wi-Fi to `always`. An automatic suspend, after 5 minutes without a touch for instance, or the Wi-Fi going off on demand, after 3 minutes, cuts SSH, and only a hand on the e-reader brings it back. Long measurements need both too.

Good to know:

- reader-hub does not know the test book: it opens through `[last-book]` but is not listed on the home screen. To try removing a book, move it to `/mnt/onboard` and remove it from the « On Board » library (only the Sage has it):

  ```sh
  tools/kobo/drive.py <ip> run <dir> 'sh:mv /mnt/onboard/.reader-hub/pilot-test-book.epub /mnt/onboard/'
  ```

- Screen: on the Libra H₂O and the Libra Colour, `/dev/fb0` is read, whose stride changes with the rotation. On the Sage only the app's own screenshot gives the image (two fingers, bottom left and top right corners), and it leaves an « Enregistré : … » message on the screen.
- Rotation: the two-finger gesture needs an arc of about 110° in one go (`turn:632,840,400,110`); 85° is read as a swipe. `open` locks the rotation against the gyroscope. While the screen is turned, the driver refuses to touch it, except with `turn`, to turn it back. On the Sage, whose rotation cannot be read, it refuses from any `turn` until reader-kobo restarts (`contrib/ssh/restart.sh <ip>`); a rotation chosen in a menu goes unnoticed there, so restart after one.
- Nickel turns the Wi-Fi off, and SSH goes with it. `drive.py <ip> nickel <dir> step...` leaves a script on the e-reader, plays the steps, which must quit to Nickel, then waits for that script to start reader-kobo again through its launcher. It can take a while: on the Libra Colour, about 2 min 30. Nickel's screen is in `<dir>/nickel.png`, except on the Sage.

What it cannot see: ghosting on the e-ink (the image read was uniform while the screen showed grey bands), the light, how it feels, waking up, the cover, the cable. Ask for a trial of those.

## Reading the logs

These work whether reader-kobo runs or not:

```sh
# the current log, then what is added to it as it comes (Ctrl-C to stop)
ssh root@<ip> cat /mnt/onboard/.adds/reader-kobo/info.log > info.log
ssh -t root@<ip> tail -f /mnt/onboard/.adds/reader-kobo/info.log

# the previous log: info.log moves there at a start, once over 256 KiB
ssh root@<ip> cat /mnt/onboard/.adds/reader-kobo/archive.log > archive.log

# a version that was rolled back; sending a build deletes it, so read it first
ssh root@<ip> cat /mnt/onboard/.adds/reader-kobo.bad/info.log > bad.log

# the kernel, since the last restart (Wi-Fi, sleep, battery)
ssh root@<ip> dmesg > dmesg.log
```

Stop `tail -f` and leave any open shell before sharing the e-reader over USB: they can keep its storage busy, as can a build whose sending was cut short. Restart the e-reader if sharing fails.

The logs name the books read: look at them before sharing them. `Settings.toml` holds the reader-hub token: do not share it.
