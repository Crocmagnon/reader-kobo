#! /bin/sh
# Turns on Kobo's own ssh server for the keys in id.pub only (doc/SSH.md). Run it again after a
# firmware update, which may restore the default configuration: root without a password.
HERE=$(cd "$(dirname "$0")" && pwd) || exit 1
CONF=/etc/ssh/sshd_config
KOBO=/mnt/onboard/.kobo
fail() { echo "ÉCHEC : $*. SSH n'est pas réglé."; exit 1; }

KEY=$(cat "${1:-$HERE/id.pub}") && [ -n "$KEY" ] || fail "clé absente"
[ -x /usr/sbin/sshd ] && [ -f "$CONF" ] || fail "sshd absent de ce firmware"
HOME_DIR=$(awk -F: '$1 == "root" { print $6; exit }' /etc/passwd)
DIR=${HOME_DIR%/}/.ssh
mkdir -p "$DIR" && chmod 700 "$DIR" || fail "dossier $DIR"
echo "$KEY" > "$DIR/authorized_keys" || fail "clé non écrite"
chmod 600 "$DIR/authorized_keys"

# sshd keeps the first value it reads, except that a Match block wins over it. Kobo's
# ForceCommand asks for a password at the first login, then ignores the commands given to ssh.
{
	echo "PasswordAuthentication no"
	sed -e '/^[[:space:]]*PasswordAuthentication/d' \
		-e '/^[[:space:]]*ForceCommand/d' \
		-e 's/^\([[:space:]]*\)PermitEmptyPasswords.*/\1PermitEmptyPasswords no/' \
		-e 's/^\([[:space:]]*\)PermitRootLogin.*/\1PermitRootLogin prohibit-password/' "$CONF"
} > "$CONF.new" || fail "configuration non écrite"
grep -q '^PasswordAuthentication no$' "$CONF.new" && grep -q '^Match User root' "$CONF.new" || fail "configuration inattendue"
grep -q '^[[:space:]]*PermitEmptyPasswords yes' "$CONF.new" && fail "mots de passe vides encore permis"
chmod 644 "$CONF.new" && mv "$CONF.new" "$CONF" || fail "configuration non remplacée"

# A password nobody knows. Without /.login_pass_set, Kobo removes it at the next start.
PASS=$(head -c 32 /dev/urandom | sha256sum | cut -c1-40)
[ ${#PASS} -eq 40 ] || fail "mot de passe"
printf '%s\n%s\n' "$PASS" "$PASS" | passwd root > /dev/null 2>&1 || fail "mot de passe"
touch /.login_pass_set || fail "/.login_pass_set"

# The two files are on different partitions: the server must never be on with the old configuration.
sync
if [ -e "$KOBO/ssh-disabled" ]; then
	mv "$KOBO/ssh-disabled" "$KOBO/ssh-enabled" || fail "ssh-enabled"
else
	touch "$KOBO/ssh-enabled" || fail "ssh-enabled"
fi
sync
echo "SSH prêt, par clé seulement. Redémarre la liseuse."
ip -4 addr 2>/dev/null | awk '/inet / && !/127\.0/ { print $2 }'
