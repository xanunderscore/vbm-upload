#!/usr/bin/env bash

set -e

pushd /workspace

docker compose build && docker save vbm-upload-browser:latest | bzip2 | ssh root@amixan.com docker load
DOCKER_HOST="ssh://root@amixan.com" compose-inline up --remove-orphans

popd
