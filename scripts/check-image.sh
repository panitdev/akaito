#!/bin/sh
# Start the server image with the limits that production sets: a read-only file
# system, no capabilities and a user without a name. Only /data is writable.
set -eu
image=${1:?usage: scripts/check-image.sh <image>}
name=akaito-check-$$
trap 'docker rm -f "$name" >/dev/null 2>&1 || true' EXIT
trap 'exit 1' HUP INT TERM

docker run -d --name "$name" --init --user 1000:1000 --read-only \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --tmpfs /data:uid=1000,gid=1000,mode=700 -p 127.0.0.1::3210 \
  -e AKAITO_ORIGIN=https://akaito.example \
  -e AKAITO_PEPPER=0000000000000000000000000000000000000000000000000000000000000000 \
  -e AKAITO_SECRET_KEY=0000000000000000000000000000000000000000000000000000000000000000 \
  "$image" >/dev/null

# The server listens only after every migration has run.
for _ in $(seq 30); do
  [ "$(docker inspect -f '{{.State.Running}}' "$name")" = true ] || break
  url=http://$(docker port "$name" 3210 | head -n 1)/
  if curl -fs -o /dev/null --max-time 2 -H 'Host: akaito.example' "$url"; then
    # The coordinator cannot reach a provider without root certificates.
    docker exec "$name" test -s /etc/ssl/certs/ca-certificates.crt || {
      echo "The image has no root certificates." >&2
      exit 1
    }
    echo "The image starts with production's limits."
    exit 0
  fi
  sleep 1
done
echo "The image did not start with production's limits:" >&2
docker logs "$name" >&2
exit 1
