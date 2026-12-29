# SSH access

Recent Kobo firmwares carry their own ssh server, off by default (seen on 4.38.23852, on the Sage and the Libra H₂O, and on 4.46.23852, on the Libra Colour). With it, a build can be installed and the logs read without a USB cable. As shipped it lets the first comer in as root and choose the password: `contrib/ssh/setup-ssh.sh` turns it on for one ssh key only.

The commands below run on the computer, from the repository, in bash or fish. Replace `<ip>` with the e-reader's address.

## Turning it on

1. Share the e-reader over USB, from Nickel. `ExcludeSyncFolders` must already be set ([README](../README.md), Installation, step 1). With `<mount>` the e-reader's folder and your own public key:

   ```sh
   mkdir -p <mount>/.adds/ssh
   cp contrib/ssh/setup-ssh.sh <mount>/.adds/ssh/
   cp ~/.ssh/id_ed25519.pub <mount>/.adds/ssh/id.pub
   cp contrib/ssh/nickelmenu-ssh <mount>/.adds/nm/ssh
   ```

   Do not rename `.kobo/ssh-disabled` by hand: the server would start without the key.
2. Eject the e-reader, then tap « Activer SSH » in NickelMenu (restart the e-reader if the entry does not show up). It says « SSH prêt, par clé seulement » and, when the Wi-Fi is on, the address. If it says « ÉCHEC », do not restart: fix what it names and tap again.
3. Restart the e-reader: the server only starts with it. Then, with the Wi-Fi on, `ssh root@<ip>` opens a shell.

Check that nobody gets in without the key; this must answer « Permission denied (publickey) »:

```sh
ssh -o PubkeyAuthentication=no root@<ip>
```

Good to know:

- The server answers only while the e-reader is awake with its Wi-Fi on. Reserve its address in the router to keep it.
- A Kobo firmware update may bring the original configuration back, which lets anyone on the network in as root. Before updating, turn the server off (next point); after, tap « Activer SSH », then restart.
- To change the key, replace `.adds/ssh/id.pub` and tap « Activer SSH »: only the new key is accepted.
- To turn it off, rename `.kobo/ssh-enabled` to `ssh-disabled` and restart. To turn it on again, use « Activer SSH », not the file.
- `scp` and `rsync` do not work: the e-reader has neither, nor an sftp server. Use `tar` and `cat` as below.
- The three e-readers tried share the same host key, which comes with the firmware: it does not tell one from another. `ssh root@<ip> cat /mnt/onboard/.kobo/version` does (the last digits are the model: 383 Sage, 384 Libra H₂O, 390 Libra Colour).

## Installing a build

For an e-reader where reader-kobo is already installed.

1. Build: `tools/kobo-build.sh` ([build guide](BUILD.md)), which fills `dist/`.
2. **On the e-reader, quit reader-kobo** to go back to Nickel, and turn the Wi-Fi on there: Nickel starts with it off.
3. Copy. This must end with `copied`; nothing is copied while reader-kobo runs:

   ```sh
   tar cz --owner=0 --group=0 -C dist . | ssh root@<ip> 'if pidof plato > /dev/null; then echo "reader-kobo is running: quit it first"; exit 1; fi; tar xzf - -C /mnt/onboard/.adds/reader-kobo && cp /mnt/onboard/.adds/reader-kobo/reader-kobo-launch.sh /mnt/onboard/.adds/ && sync && echo copied'
   ```

4. Check every file; this must print only `checked`:

   ```sh
   ssh root@<ip> 'cd /mnt/onboard/.adds/reader-kobo && if sha256sum -c MANIFEST > /tmp/check; then echo checked; else grep -v ": OK$" /tmp/check; fi'
   ```

   If the copy was cut short or a file differs, copy again before starting reader-kobo.
5. **On the e-reader, open « Reader hub » from NickelMenu**: the new build runs. No restart is needed.

The copy keeps `Settings.toml`, the logs, the dictionaries and the books. Unlike an update through reader-hub, it keeps no previous version and does not roll back a build that crashes: install the older build, or the latest release's package, the same way.

A build made this way is called `dev`, so reader-kobo may offer the latest release as an update (« màj · »). Refuse it when it is older than the build.

## Reading the logs

These work whether reader-kobo runs or not:

```sh
# the current log, then what is added to it as it comes (Ctrl-C to stop)
ssh root@<ip> cat /mnt/onboard/.adds/reader-kobo/info.log > info.log
ssh -t root@<ip> tail -f /mnt/onboard/.adds/reader-kobo/info.log

# the previous log: info.log moves there at a start, once over 256 KiB
ssh root@<ip> cat /mnt/onboard/.adds/reader-kobo/archive.log > archive.log

# a version that an update rolled back
ssh root@<ip> cat /mnt/onboard/.adds/reader-kobo.bad/info.log > bad.log

# the kernel, since the last restart (Wi-Fi, sleep, battery)
ssh root@<ip> dmesg > dmesg.log
```

Stop `tail -f` and leave any open shell before sharing the e-reader over USB: they can keep its storage busy.

The logs name the books read: look at them before sharing them. `Settings.toml` holds the reader-hub token: do not share it.
