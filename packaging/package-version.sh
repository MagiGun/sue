# Read the public and package versions without requiring Python in the
# Arch or Debian build containers. Keep the CI suffix on Linux packages.
set -eu
version=$1
if [[ ! "$version" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)([-+][a-zA-Z0-9.+-]+)?$ ]]; then
  echo "Invalid Sue version: $version" >&2
  exit 1
fi
base=${version%%[-+]*}
read -r public package < "$(dirname "$0")/package-version.txt"
package=${package%$'\r'}
case "$base" in
  "$public") printf '%s\n' "$package${version#"$base"}" ;;
  "$package") echo "$package is reserved for Sue $public" >&2; exit 1 ;;
  *) printf '%s\n' "$version" ;;
esac
