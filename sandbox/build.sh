#!/bin/bash
# Build the sandbox image and check it, for the processor this runs on. It
# needs Docker on Linux.
#
#   sandbox/build.sh <name:tag>            build and check
#   sandbox/build.sh <name:tag> --push     and push it, compressed with zstd
set -euo pipefail
cd "$(dirname "$0")"
name=$1
# A sandbox's first start on a new computer waits for this download.
limit=$((2 * 1000 * 1000 * 1000))

docker buildx build --quiet --load --tag "$name" .
docker run --rm --volume "$PWD/check.sh:/check.sh:ro" "$name" bash /check.sh
size=$(docker save "$name" | zstd -9 -T0 | wc -c)
echo "$name: $((size / 1000000)) MB compressed"
[ "$size" -le "$limit" ] || { echo "over the limit of $((limit / 1000000)) MB"; exit 1; }
if [ "${2-}" = --push ]; then
  docker buildx build --quiet --output "type=image,name=$name,push=true,oci-mediatypes=true,compression=zstd,compression-level=9,force-compression=true" .
fi
