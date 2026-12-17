# shellcheck shell=bash
# Shared by the fetch and update scripts: per-browser source repository.

repo_url() {
  case "$1" in
    firefox) echo https://github.com/mozilla-firefox/firefox.git ;;
    chromium) echo https://github.com/chromium/chromium.git ;;
    *)
      echo "error: unknown browser '$1' (expected firefox or chromium)" >&2
      return 2
      ;;
  esac
}
