# Wi-Fi Kobo : connexion lente (issue #79, fait) puis plantage à froid de la Libra Colour (en cours)

- Issue #79 : https://github.com/Crocmagnon/reader-kobo/issues/79 (fermée)
- PR #81 fusionnée : https://github.com/Crocmagnon/reader-kobo/pull/81
- Branche de suite : `fix/wifi-dhcp-wait-followup`, poussée, pas encore de PR. Clone principal, pas de worktree.

## Étapes

- [x] Lecture du code (2026-12-19).
- [x] Mesure sur la Colour (2026-12-19) : 1er DISCOVER à +2,5 s, association `COMPLETED` à +3,6 s, 2e DISCOVER 10 s après (`-T10`), bail à +14,2 s. Nickel : ~6 s.
- [x] Correctif `udhcpc` lancé à `wpa_state=COMPLETED` : Colour 5,6 à 6,0 s (d2abf05). Revue Opus « fusionnable » ; PR #81 fusionnée (0540ecf), #79 fermée. Pas dans une release (dernière : 2026.12.4 du 11/12).
- [x] Suite, commit `d188ab6` (remarques du relecteur) : second `killall -q udhcpc` dans `wifi-disable.sh` ; ligne `wifi: … associated, starting DHCP` / `not associated, starting DHCP anyway` dans `info.log`. Non essayé sur liseuse.
- [x] Essai sans le `sleep 1` MediaTek : abandonné (1re connexion OK en 4,9 s, puis plantages, qui venaient sans doute en fait du chemin à froid ci-dessous) ; le `sleep 1` reste, comme Nickel et KOReader.
- [x] Plantage à froid localisé (trace synchronisée) : Wi-Fi coupé dans Nickel au démarrage → modules MediaTek non chargés ; notre script les `insmod`, `/proc/driver/wmt_dbg` n'existe pas, `echo 1 > /dev/wmtWifi` fait planter le noyau (redémarrage, `info.log` perd ses dernières écritures). Préexistant, pas dû à #81. Lancer seulement `wmt_launcher` ne suffit pas (2/2 plantages).
- [x] Cause trouvée par shell (2026-12-19) : `libnickel.so.1` contient `/usr/bin/wmt_loader > /dev/null &` puis `/usr/bin/wmt_launcher -p /lib/firmware > /dev/null &`. `wmt_loader` ouvre `/dev/wmtdetect`, détecte la puce (chip id) et `insmod` les autres modules depuis `/drivers/mt8113t-ntx/mt66xx/`. `/usr/bin/timeout` existe.
- [x] Correctif commité `a7b4104` (non essayé) dans `scripts/wifi-enable.sh`, branche wmt : `insmod wmt_drv` si absent ; si `wmt_launcher` ne tourne pas : `timeout 10 wmt_loader`, modules manquants, `wmt_launcher -p /lib/firmware &` ; attente de `/proc/driver/wmt_dbg` (50 × 0,2 s), sinon ligne `wifi: … MediaTek chip not ready, left off` et `exit 1` (garde-fou anti-plantage).
- [x] Essai à froid (2026-12-19, version tracée) : connexion OK, 4 cycles. `wmt_loader` renvoie 255 mais charge les modules ; `wmt_dbg` présent tout de suite ; association → bail en ~2 s. Mais partage USB depuis Plato en échec (« could not start usb sharing », `umount /mnt/onboard: busy`) : `wmt_launcher` hérite du dossier courant de Plato (`/mnt/onboard/.adds/reader-kobo`) et survit à `wifi-disable.sh` (la boucle `dmesg` de la trace aussi, 60 s).
- [x] Correctif `2f63942` : `wmt_launcher` lancé depuis `/`, stdin/stdout sur `/dev/null`. Posé sur la Colour (version du dépôt, sans trace).
- [x] Essai (2026-12-19) : à froid, synchro OK en 6 s, partage USB depuis Plato OK.
- [ ] Essai retour dans Nickel avec le Wi-Fi (`wmt_launcher` déjà lancé par nous) et essai de la suite (`d188ab6`).
- [ ] PR #82 https://github.com/Crocmagnon/reader-kobo/pull/82 ouverte ; relecture Opus : « fusionnable » sur `99f72ca` ; ajout de la ligne info.log de l'initialisation (`e1d9144`, posé sur la Colour), re-relecture « fusionnable » sur `e1d9144` (le `$?` après `$(date)` dans la même ligne est correct sous ash, pas sous bash normal : laissé, le script tourne sous `/bin/sh` BusyBox) ; fusion selon CLAUDE.md après relecture et essai Nickel.
- [ ] Nettoyage de la liseuse (voir plus bas).

**Next step** : essai retour dans Nickel par Gabriel (et vérifier dans `info.log` la ligne « setting the MediaTek chip up »). Puis fusion, nettoyage liseuse. Soupçons non bloquants du relecteur laissés : course résiduelle du 2e `killall udhcpc` (wpa_supplicant lent à quitter) ; `udhcpc` et la boucle d'attente lancés depuis le dossier de Plato (préexistant #81, le partage USB passe par wifi-disable). H₂O non essayée.

## État de la liseuse (Colour)

- `.adds/reader-kobo/scripts/wifi-enable.sh` = celui de `2f63942` (sans trace) ; traces supprimées.
- `Settings.toml` : `wifi = "on-demand"` (copie d'avant mes essais : `.git/Settings.toml.colour.bak`).
- Temporaire, à retirer à la fin : `.adds/nm/diag-shell` (entrées « Shell diag (on/off) », « Adresse IP » ; shell root `tcpsvd` port 2023 sans authentification, actif jusqu'au prochain redémarrage), `.adds/nm/diag-wifi` + `.adds/diag-wifi.sh` (entrée « Diag Wi-Fi »), `.adds/diag-wifi-*.txt`, `.adds/reader-kobo/wifi-trace.log`, `wifi-dmesg.log`. À la fin, remettre les `wifi-enable.sh` / `wifi-disable.sh` du dépôt.
- IP de la Colour : 192.168.0.123 ; shell : `printf '<cmds>\nexit\n' | timeout 30 ncat 192.168.0.123 2023` (lecture seule promise à Gabriel : ne rien modifier par le shell).

Later : un disable puis enable très rapide pendant l'attente de l'association peut laisser deux `udhcpc` ; bénin, le disable suivant les tue.

**Decisions** :
- Enquête par shell root sur le réseau local plutôt qu'un simple garde-fou : choix de Gabriel le 2026-12-19, donné avant le `/clear` ; le redemander en une ligne avant de relancer le shell.
- Le `sleep 1` du chemin MediaTek reste.

**Blocked** : rien.

## En cours

Rien en arrière-plan. Fusion de #82 (`--match-head-commit e1d9144`, ou tête courante si seuls des commits `state.md` ont suivi) dès que l'essai Nickel est OK.

## Pour l'utilisateur, non lu

- Demandé : essai retour dans Nickel (quitter Reader hub après une synchro, allumer le Wi-Fi dans Nickel, vérifier qu'il se connecte), sur la liseuse éjectée.
- PR #82 : relecture « fusionnable » sur `e1d9144` ; reste l'essai Nickel avant fusion.
