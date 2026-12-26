#!/bin/sh
# Install the latest Akaito CLI. Debian and Arch systems get a native package.
# Others get the static binary in ~/.local/bin.
set -eu

main() {
    base=${AKAITO_RELEASE_URL:-https://github.com/panitdev/akaito/releases/latest/download}
    [ "$(uname -s)" = Linux ] || fail "Akaito supports Linux only. Linux만 지원합니다."
    case $(uname -m) in
        x86_64 | amd64) arch=x86_64 deb=amd64 ;;
        aarch64 | arm64) arch=aarch64 deb=arm64 ;;
        *) fail "Unsupported CPU: $(uname -m). 지원하지 않는 CPU입니다." ;;
    esac

    dir=$(mktemp -d)
    trap 'rm -rf "$dir"' EXIT
    # apt reads local packages as its own user.
    chmod 755 "$dir"
    cd "$dir"
    fetch SHA256SUMS

    if command -v pacman >/dev/null; then
        get "akaito-.*-$arch\.pkg\.tar\.zst"
        root pacman -U --noconfirm "./$file"
    elif command -v apt-get >/dev/null; then
        get "akaito_.*_$deb\.deb"
        root apt-get install -y "./$file"
    else
        get "akaito-$arch-linux\.tar\.gz"
        tar -xzf "$file" akaito
        mkdir -p "$HOME/.local/bin"
        install -m 755 akaito "$HOME/.local/bin/akaito"
        echo "Installed in $HOME/.local/bin. Add it to PATH if needed."
        echo "$HOME/.local/bin에 설치했습니다. 필요하면 PATH에 추가하세요."
        [ -x /usr/bin/git ] || echo "Akaito needs /usr/bin/git. /usr/bin/git이 필요합니다."
        "$HOME/.local/bin/akaito" --version
        return
    fi
    /usr/bin/akaito --version
}

fail() {
    echo "$1" >&2
    exit 1
}

fetch() {
    curl -fsSL --retry 3 -o "$1" "$base/$1"
}

# Find one release file by pattern, download it and check it.
get() {
    file=$(sed -n "s/^[0-9a-f]\{64\}  \($1\)\$/\1/p" SHA256SUMS)
    [ "$(printf '%s\n' "$file" | grep -c .)" = 1 ] || fail "No matching release file. 맞는 릴리스 파일이 없습니다."
    fetch "$file"
    grep -F "  $file" SHA256SUMS | sha256sum -c -
}

root() {
    if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi
}

# Run only after the whole script has arrived.
main
