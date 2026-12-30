#!/usr/bin/env bash
# Build the upstream userspace backend and configuration tool locally, without installation.
set -euo pipefail
cd "$(dirname "$0")/.."
dest="${CARGO_TARGET_DIR:-target}/awg"
mkdir -p "$dest"
cd "$dest"
fetch() {
    local dir=$1 repo=$2 tag=$3 commit=$4
    if [[ ! -d $dir ]]; then
        git -c advice.detachedHead=false clone --depth 1 --branch "$tag" "https://github.com/amnezia-vpn/$repo.git" "$dir"
    fi
    if [[ $(git -C "$dir" rev-parse HEAD) != "$commit" ]] || ! git -C "$dir" diff --quiet HEAD --; then
        echo "Unexpected source revision or local changes in $dir" >&2
        exit 1
    fi
}
fetch engine amneziawg-go v3.1.20261221 1015ffbe5c7c17b1911521bdd9c8f63b8bfc5c11
fetch tools amneziawg-tools v3.1.20260812 ee0f0a9aa34ff0a0da4b3433b9512781cfe02843
go_bin=${GO:-go}
if [[ -z ${GO:-} && -x /usr/local/go/bin/go ]]; then go_bin=/usr/local/go/bin/go; fi
(cd engine && "$go_bin" build -mod=readonly -trimpath -o ../amneziawg-go .)
make -C tools/src wg
install -m 755 tools/src/wg awg
