# Bookconv web app

Converts books inside the browser, using the same Rust code as the command line compiled to WebAssembly. Conversion does not upload books. No account is needed.

The site is static files with no dependencies or bundler. It needs no server of its own.

## Build and run

```sh
rustup target add wasm32-wasip1
sh web/build.sh
python3 -m http.server 8000 --directory web/public
```

Open <http://localhost:8000>. Run `sh web/build.sh` again after changing the Rust code.

## Test

Build the command line first, because the tests compare its output with the browser's:

```sh
cargo build --release --locked
node --test web/test/
```

## Publish

Build, then upload `web/public/` to any static host over HTTPS. Two settings matter:

- Serve `bookconv.wasm` as `application/wasm`.
- Compress it. It is about 8.7 MB, or 2.1 MB with Brotli.

`web/public/bookconv.wasm` is not in Git, so build it before each upload.

## Optional sign-in

Without this setup the app shows no sign-in. With it, people can sign in by email code to sync their saved library. Converting still needs no account, and books are converted in the browser either way.

1. Create a Supabase project and run [`supabase/schema.sql`](supabase/schema.sql) in its SQL editor. The rules in it let each person read and change only their own books.
2. In the project's email template for sign-in, include `{{ .Token }}` so that the email contains the code.
3. Deploy the `gate` and `account` edge functions for email requests and account deletion. The browser checks for abuse only when someone requests a code.
4. Save the project address and its publishable key. Never use the secret key here:

   ```sh
   node web/configure.mjs https://your-project.supabase.co sb_publishable_your_key
   ```

This writes `public/config.js` and allows that address in the page's security policy. Books over 50 MB stay in the browser.

## Limits

- Markdown files cannot load pictures from other files on the computer. Use the command line for those.
- The browser and the device's memory limit the size of a book.
