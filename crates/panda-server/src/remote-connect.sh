# What `ssh` runs on the other computer (`remote::Remote::command`): `panda
# connect`, Panda fetched first where it is missing and the person's settings
# allow it ($0 is then `install`). One ssh does both, since another would ask
# for another code. Sent on one line, in single quotes, to whatever shell the
# person has there: the comments are taken out and the lines joined by spaces,
# so each statement ends in a semicolon, and there is no single quote, no
# backslash and no exclamation mark (a test looks). The `panda` of the Mac's
# application only opens files in it: not that one.
PATH="$PATH:$HOME/.local/bin:/usr/local/bin:/opt/homebrew/bin";
export PATH;
p=$(command -v panda);
[ -L "$p" ] && p=$(readlink "$p");
case "$p" in "" | *.app/Contents/Resources/bin/panda) ;; *) exec panda connect;; esac;
at="${XDG_DATA_HOME:-$HOME/.local/share}/panda-remote";
[ -x "$at/panda/panda" ] && exec "$at/panda/panda" connect;
[ "$0" = install ] || exit 127;
fail() { echo "panda: $*" >&2; exit 125; };
case "$(uname -s)-$(uname -m)" in
Linux-x86_64) pack=panda-linux-x86_64;;
Linux-aarch64) pack=panda-linux-aarch64;;
Darwin-arm64) pack=panda-macos-arm64;;
Darwin-x86_64) pack=panda-macos-x86_64;;
*) fail "there is no release of Panda for $(uname -sm)";;
esac;
case "$(ldd --version 2>&1)" in *musl*) pack="$pack-musl";; esac;
from=https://github.com/ickc/panda-editor/releases/download/continuous;
get() { if command -v curl >/dev/null; then curl -fsSL "$1"; else wget -qO- "$1"; fi </dev/null; };
mask=$(umask); umask 077;
echo "panda: not found on $(uname -n): fetching it into $at (about 110 MB)" >&2;
mkdir -p "$at" && new=$(mktemp -d "$at/new.XXXXXX") || fail "$at cannot be written";
stop() { rm -rf "$new"; fail "$*"; };
get "$from/$pack.tar.gz" >"$new/pack" || stop "$from/$pack.tar.gz could not be fetched";
want=$(get "$from/SHA256SUMS" | while read -r sum name; do [ "$name" = "$pack.tar.gz" ] && echo "$sum"; done);
got=$( { sha256sum "$new/pack" || shasum -a 256 "$new/pack"; } 2>/dev/null | cut -d " " -f 1);
[ -n "$want" ] && [ "$want" = "$got" ] || stop "what was fetched is not what was released (its SHA-256 differs)";
tar -xzof "$new/pack" -C "$new" && [ -x "$new/$pack/panda" ] || stop "$pack.tar.gz could not be unpacked";
[ -e "$at/panda" ] || mv "$new/$pack" "$at/panda" || stop "$at cannot be written";
rm -rf "$new"; umask "$mask";
exec "$at/panda/panda" connect
