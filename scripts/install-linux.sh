#!/usr/bin/env bash
# Build as the desktop user. Only system-wide installation needs sudo.
set -euo pipefail
cd "$(dirname "$0")/.."
if (( EUID == 0 )); then echo 'Запустите сборку обычным пользователем.' >&2; exit 1; fi
if (( $# == 0 )); then
    bin="$HOME/.local/bin"
    lib=/usr/local/libexec/veyra
    install_system=(sudo install -o root -g root)
elif [[ $# == 2 && $1 == --stage && -n $2 && $2 != / ]]; then
    bin="$2/bin"
    lib="$2/libexec/veyra"
    install_system=(install)
else
    echo 'Usage: scripts/install-linux.sh [--stage DIR]' >&2
    exit 2
fi
scripts/build-awg.sh
cargo build --locked --release -p veyra -p veyra-daemon -p veyra-transport --bins
target=${CARGO_TARGET_DIR:-target}
"${install_system[@]}" -d -m 755 "$lib"
"${install_system[@]}" -m 755 "$target/release/veyra-net" "$target/awg/awg" "$target/awg/amneziawg-go" "$lib/"
mkdir -p "$bin"
install -m 755 "$target/release/veyra" "$target/release/veyrad" "$bin/"
printf 'Готово. Файлы установлены в %s и %s\n' "$bin" "$lib"
