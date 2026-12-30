#! /bin/sh

if ! [ -e Settings.toml ]; then
	cat <<- EOF > Settings.toml
	selected-library = 0
	[[libraries]]
	name = "Example"
	path = "$PWD"
	EOF
fi

./service.sh run_emulator "$@"
