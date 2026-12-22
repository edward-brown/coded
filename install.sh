#!/bin/sh
# Builds coded and puts it on your path.
set -e
cd "$(dirname "$0")"
PATH="$PATH:$HOME/.cargo/bin"
if ! command -v cargo >/dev/null; then
    echo "Rust isn't installed. Get it from https://rustup.rs and run this again." >&2
    exit 1
fi
cargo install --path . --locked --force
bin="${CARGO_HOME:-$HOME/.cargo}/bin"
# Ask a normal interactive shell, since that's where coded will be typed.
if zsh -ic 'command -v coded' >/dev/null 2>&1; then
    echo "Done. Type coded in any git repository."
else
    printf '\n# Rust programs, including coded\nexport PATH="%s:$PATH"\n' "$bin" >> "$HOME/.zshrc"
    echo "Done. Added $bin to your path in ~/.zshrc. Open a new terminal and type coded."
fi
