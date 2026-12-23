#!/usr/bin/env bash

# Example usage script for cyp CLI

# Check if cyp-cli is available
if ! command -v cyp &> /dev/null; then
    echo "cyp command not found. Please build and install cyp-cli first."
    exit 1
fi

echo "=== cyp CLI Usage Examples ==="
echo

echo "1. List connected devices:"
cyp devices
echo

echo "2. List all enabled packages:"
cyp list --state enabled | head -20
echo "... (showing first 20)"
echo

echo "3. Search for Google packages:"
cyp list --search google | head -10
echo "... (showing first 10)"
echo

echo "4. Show info about a package (example):"
echo "cyp info com.google.android.gms"
echo

echo "5. Dry-run uninstall (safe to test):"
echo "cyp uninstall com.example.package --dry-run"
echo

echo "6. Start interactive mode:"
echo "cyp repl"
echo

echo "=== Generate shell completions ==="
echo "For bash: cyp completions bash > ~/.local/share/bash-completion/completions/cyp"
echo "For zsh:  cyp completions zsh > ~/.local/share/zsh/site-functions/_cyp"
echo "For fish: cyp completions fish > ~/.config/fish/completions/cyp.fish"

