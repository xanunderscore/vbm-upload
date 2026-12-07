Put your secrets in `./secrets` in `KEY=VALUE` format.

## Required stuff for the app to run

### Environment variables

- Discord oauth settings:
  - `OID_CLIENT_ID`
  - `OID_CLIENT_SECRET`
  - `OID_REDIRECT`
  - If you set the environment variable `VBM_DISABLE_AUTH` to any value, the contents of the above variables don't matter (though they still need to be set).
- AWS:
  - `AWS_ACCESS_KEY_ID`
  - `AWS_SECRET_ACCESS_KEY`
- Database:
  - IDK yet

### Files

`users.toml` with `users = ["..."]`.

## Configurable stuff

- `BUCKET_NAME` - you probably need to change this unless you convince me to give you access to my testing bucket.
- `SESSION_KEY` - this is a filepath, **not** key contents. The webserver saves a randomly generated session key here.
- `DATABASE_URL` for sqlx. The default one works out of the box with the dev container (after you run `sqlx migrate run`).
