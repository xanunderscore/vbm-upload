#!/usr/bin/env bash

files=($(aws s3 ls s3://vbm-upload/replays --recursive | awk '{print $4}'))

for file in "${files[@]}"; do
    IFS='-' read -r parent child <<< "$file"
    IFS='_' read -r prefix suffix <<< "$child"
    if [ "$prefix" = "" ]; then
        prefix="unknown"
    fi
    id_prefix="${parent#replays/}"
    aws s3 mv "s3://vbm-upload/$file" "s3://vbm-upload/$prefix/$id_prefix-$suffix"
done
