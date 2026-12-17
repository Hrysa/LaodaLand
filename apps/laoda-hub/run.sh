#!/bin/sh
set -eu
project_root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$project_root"
export MIOT_PROFILE="${MIOT_PROFILE:-xiaomi_home}"
export LAODA_BIND="${LAODA_BIND:-0.0.0.0:8787}"
exec cargo run --locked -p laoda-hub
