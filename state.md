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
- [ ] Essai à froid sur la Colour avec la version tracée.
- [ ] Essai retour dans Nickel avec le Wi-Fi (`wmt_launcher` déjà lancé par nous) et essai de la suite (`d188ab6`).
- [ ] PR (suite #81 + correctif à froid), relecture Opus (skill `relecture`), fusion selon CLAUDE.md.
- [ ] Nettoyage de la liseuse (voir plus bas).

**Next step** : quand Gabriel rebranche la Colour (`/run/media/gaugendre/KOBOeReader`, `.kobo/version` finit par `390`) : copier `.git/wifi-enable.traced.sh` (version tracée de `a7b4104` : trace synchronisée dans `.adds/reader-kobo/wifi-trace.log`, `dmesg` toutes les 0,5 s dans `wifi-dmesg.log`) vers `.adds/reader-kobo/scripts/wifi-enable.sh`, supprimer les anciens `wifi-trace.log`/`wifi-dmesg.log`, `sync`. Puis lui : éjecter, Wi-Fi coupé dans Nickel, arrêt complet, rallumer, lancer Reader hub, dire s'il se connecte / erreur / plantage, rebrancher. Lire la trace.

## État de la liseuse (Colour)

- `.adds/reader-kobo/scripts/wifi-enable.sh` = celui de `origin/main` (correctif #81, sans trace).
- `Settings.toml` : `wifi = "on-demand"` (copie d'avant mes essais : `.git/Settings.toml.colour.bak`).
- Temporaire, à retirer à la fin : `.adds/nm/diag-shell` (entrées « Shell diag (on/off) », « Adresse IP » ; shell root `tcpsvd` port 2023 sans authentification, actif jusqu'au prochain redémarrage), `.adds/nm/diag-wifi` + `.adds/diag-wifi.sh` (entrée « Diag Wi-Fi »), `.adds/diag-wifi-*.txt`, `.adds/reader-kobo/wifi-trace.log`, `wifi-dmesg.log`. À la fin, remettre les `wifi-enable.sh` / `wifi-disable.sh` du dépôt.
- IP de la Colour : 192.168.0.123 ; shell : `printf '<cmds>\nexit\n' | timeout 30 ncat 192.168.0.123 2023` (lecture seule promise à Gabriel : ne rien modifier par le shell).

Later : un disable puis enable très rapide pendant l'attente de l'association peut laisser deux `udhcpc` ; bénin, le disable suivant les tue.

**Decisions** :
- Enquête par shell root sur le réseau local plutôt qu'un simple garde-fou : choix de Gabriel le 2026-12-19, donné avant le `/clear` ; le redemander en une ligne avant de relancer le shell.
- Le `sleep 1` du chemin MediaTek reste.

**Blocked** : attente que Gabriel rebranche la Colour.

## En cours

Rien en arrière-plan.

## Pour l'utilisateur, non lu

- Demandé : rebrancher la Colour en USB pour y mettre la version tracée du correctif à froid, puis : Wi-Fi coupé dans Nickel, arrêt complet, Reader hub, rebrancher. En attendant : laisser le Wi-Fi allumé dans Nickel (sinon reader-kobo fait planter la liseuse).
- Cause du plantage trouvée : Nickel lance `wmt_loader` (détection de la puce) puis `wmt_launcher` avant d'allumer la puce MediaTek ; notre script ne le faisait pas. Bug préexistant, pas dû à #81.
- #79 corrigé (PR #81 fusionnée, connexion Colour 5,6 à 6,0 s au lieu de ~14 s) ; H₂O non essayée.
