#!/bin/sh
# Optional on-device call transcription. No account or service needed.
set -eu
dir="${NUMO_HOME:-$HOME/Library/Application Support/Numo}/models"
umask 077
mkdir -p "$dir"
cd "$dir"
install_model() {
    name=$1 sha=$2 source=$3 # source is the file's full path on Hugging Face
    if echo "$sha  $name" | shasum -a 256 -c - >/dev/null 2>&1; then
        return
    fi
    tmp=$(mktemp "./$name.XXXXXXXX")
    trap 'rm -f "$tmp"' EXIT
    curl --fail --location --silent --show-error --retry 3 --proto '=https' \
        "https://huggingface.co/$source" -o "$tmp"
    echo "$sha  $tmp" | shasum -a 256 -c -
    mv "$tmp" "$name"
    trap - EXIT
}
install_model ggml-silero-v6.2.0.bin \
    2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987 \
    ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin
install_model cohere-transcribe-2.0-nano-Q5_K_M.gguf \
    b4777c482d026ef4f9b9df26692e41abf0a214cf4324ebbee86756e97c16286f \
    handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q5_K_M.gguf
echo "Speech is ready for your next call."
