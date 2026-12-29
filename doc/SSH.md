# SSH access

Recent Kobo firmwares carry their own ssh server, off by default (seen on 4.38.23852, on the Sage and the Libra H₂O, and on 4.46.23852, on the Libra Colour). With it, a build can be installed and the logs read without a USB cable. As shipped it lets the first comer in as root and choose the password: `contrib/ssh/setup-ssh.sh` turns it on for your own ssh keys only, from reader-kobo's menu or from Nickel.

The commands below run on the computer, from the repository, in bash or fish. Replace `<ip>` with the e-reader's address.

## From reader-kobo

The main menu's « SSH » entry, only there if the firmware has the server, says whether it is on, the address when the Wi-Fi is connected, and how many keys it accepts. It needs your public keys in `.adds/ssh/id.pub`, one per line, put there once over USB:

```sh
mkdir -p <mount>/.adds/ssh
cp ~/.ssh/id_ed25519.pub <mount>/.adds/ssh/id.pub
```

« Activer » sets the server up and starts it at once, without restarting the e-reader; it stays on after a restart. If it says « ÉCHEC », the server is off: `info.log` has the details. « Désactiver » stops it, open sessions included, and it stays off.

## Turning it on from Nickel

For the first use of an e-reader without reader-kobo.

1. Share the e-reader over USB, from Nickel. `ExcludeSyncFolders` must already be set ([README](../README.md), Installation, step 1). With `<mount>` the e-reader's folder and your own public key (`id.pub` takes several, one per line: one per computer):

   ```sh
   mkdir -p <mount>/.adds/ssh
   cp contrib/ssh/setup-ssh.sh <mount>/.adds/ssh/
   cp ~/.ssh/id_ed25519.pub <mount>/.adds/ssh/id.pub
   cp contrib/ssh/nickelmenu-ssh <mount>/.adds/nm/ssh
   ```

   Do not rename `.kobo/ssh-disabled` by hand: the server would start without the keys.
2. Eject the e-reader, then tap « Activer SSH » in NickelMenu (restart the e-reader if the entry does not show up). It says « SSH prêt, par clé seulement » and, when the Wi-Fi is on, the address. If it says « ÉCHEC », do not restart: fix what it names and tap again.
3. Restart the e-reader: the server only starts with it. Then, with the Wi-Fi on, `ssh root@<ip>` opens a shell.

Check that nobody gets in without a key; this must answer « Permission denied (publickey) »:

```sh
ssh -o PubkeyAuthentication=no root@<ip>
```

Good to know:

- The server answers only while the e-reader is awake with its Wi-Fi on. Reserve its address in the router to keep it.
- A Kobo firmware update may bring the original configuration back, which lets anyone on the network in as root. Before updating, turn the server off (« Désactiver », or two points below); after, turn it on again (from Nickel, restart afterwards). If you forget, reader-kobo sets the keys-only configuration again when it starts, closes the open sessions and says « SSH réparé »; until then, the e-reader is open.
- To add or remove a key, edit `.adds/ssh/id.pub`, then tap « Activer SSH » in NickelMenu, or « Désactiver » then « Activer » in reader-kobo: only the keys in the file are accepted.
- To turn it off without reader-kobo, rename `.kobo/ssh-enabled` to `ssh-disabled` and restart. To turn it on again, use « Activer SSH », not the file.
- `scp` and `rsync` do not work: the e-reader has neither, nor an sftp server. Use `tar` and `cat` as below.
- The three e-readers tried share the same host key, which comes with the firmware: it does not tell one from another. `ssh root@<ip> cat /mnt/onboard/.kobo/version` does (the last digits are the model: 383 Sage, 384 Libra H₂O, 390 Libra Colour).

## Installing a build

For an e-reader where reader-kobo is already installed.

1. Build: `tools/kobo-build.sh` ([build guide](BUILD.md)), which fills `dist/`.
2. Wake the e-reader and turn its Wi-Fi on. reader-kobo may keep running, and you may keep reading.
3. Send the build. This must end with a line that starts with `ready`; if it does not, the installed version is untouched, and the build can be sent again. After interrupting it yourself, wait a minute first:

   ```sh
   contrib/ssh/install-build.sh <ip>
   ```

4. Restart reader-kobo, whenever convenient: the new build runs.

   ```sh
   contrib/ssh/restart.sh <ip>
   ```

   It saves the reading position and the settings, a book open included, and ends with a line that starts with `restarted`. It refuses when the running reader-kobo is too old for it: then, and at any time, tap « Restart Plato » in the main menu. From Nickel, opening « Reader hub » does the same, and so does the end of a USB share started from reader-kobo.

   Your files in `.adds/reader-kobo` (dictionaries, styles, `config.sh`) are copied when the build is sent. Do not add or change any between sending and restarting: the new build would not have them.
5. Check in `info.log` that the build was taken: `update: switched to dev`, then `dev validated` after 30 seconds. `not switching to dev` says why it was not.

A build that does not start is rolled back automatically. `Settings.toml`, the logs, the dictionaries and your other files are kept, and the previous version stays in `reader-kobo.prev`. Do not update reader-kobo from reader-hub while the script runs: both use `reader-kobo.new`.

A change to `contrib/plato.sh` only runs once you quit to Nickel and open « Reader hub » again: a restart, from the menu or from `restart.sh`, restarts the program only, not this script.

As with an update, the launcher `.adds/reader-kobo-launch.sh` is not replaced. After a change to it, and once the new build runs:

```sh
ssh root@<ip> 'cp /mnt/onboard/.adds/reader-kobo/reader-kobo-launch.sh /mnt/onboard/.adds/ && sync'
```

A build made this way is called `dev`, so reader-kobo may offer the latest release as an update (« màj · »). Refuse it when it is older than the build.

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
