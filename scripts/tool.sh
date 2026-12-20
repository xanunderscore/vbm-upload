#!/usr/bin/env bash

set -e

export DOCKER_HOST="ssh://root@amixan.com"

case "$1" in
    migrate)
        docker exec -t vbm-upload-browser-1 vbm-upload migrate
        ;;
    dump)
        docker exec -t vbm-upload-database-1 pg_dump -U vbm -a > /tmp/prod.sql
        ;;
    psql)
        docker exec -it vbm-upload-database-1 psql -U vbm
        ;;
    logs)
        docker compose logs -f -n 50 "${@:2}"
        ;;
    *)
        echo "don't know command $1"
        ;;
esac
