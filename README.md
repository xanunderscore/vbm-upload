## Required setup

- AWS credentials
- An s3 bucket named `vbm-upload` (until I make this configurable)
- `OID_CLIENT_ID` and `OID_CLIENT_SECRET`, set to your Discord developer application's id/secret
  - These can be set in a file in `secrets/`, see below
- `users.toml`, with contents `users = ["put usernames here"]`

### Debug mode behavior

1. The webserver will load environment variables from text files in `./secrets`, if lines are of the format `VAR=VALUE` (the same format that `docker-compose` uses).
2. Authentication is skipped (all requests are assumed to be logged in). This is for testing convenience. If you specifically want to test authentication, just remove the `#[cfg(not(debug_assertions))]` in `auth.rs`.

## Other stuff

This webapp doesn't handle uploading. See `docker-compose.yml`. There is a separate standalone service that uploads all requests to S3.
