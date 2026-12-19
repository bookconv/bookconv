#!/bin/sh
# Runs the SQL in a throwaway Postgres (15 or newer), with stand-ins for what Supabase provides.
set -eu
cd "$(dirname "$0")"
PATH="${PG_BIN:-$(pg_config --bindir)}:$PATH"
dir=$(mktemp -d)
port=${PG_PORT:-54329}
stop() { pg_ctl -D "$dir/data" -m immediate stop >/dev/null 2>&1 || true; rm -rf "$dir"; }
trap stop EXIT INT TERM
initdb -D "$dir/data" -U postgres -A trust >/dev/null
pg_ctl -D "$dir/data" -o "-c listen_addresses=127.0.0.1 -c unix_socket_directories='' -p $port" -l "$dir/log" -w start >/dev/null
run() { psql -h 127.0.0.1 -p "$port" -U postgres -X -q -v ON_ERROR_STOP=1 "$@"; }
run -f database-supabase.sql
# Twice, because a site owner runs these again to update.
for pass in 1 2; do run -f ../supabase/schema.sql -f ../supabase/abuse.sql 2>&1 | grep -v "NOTICE" || true; done
run -o /dev/null -f database.sql
# Parallel inserts must not slip past the limit of three books together.
# The pause comes after the check, so that without its lock they would.
run -c "create function test.pause() returns trigger language plpgsql as 'begin perform pg_sleep(0.1); return new; end'" \
  -c "create trigger slow before insert on public.library_books for each row execute function test.pause()"
run -c "update public.library_limits set max_books = 3" -c "truncate public.library_books"
for n in 1 2 3 4 5 6 7 8 9 10; do
  run -c "set role authenticated" -c "set request.jwt.claim.sub = '11111111-1111-4111-8111-111111111111'" \
    -c "insert into public.library_books (id, user_id, name, format, size) values (gen_random_uuid(), '11111111-1111-4111-8111-111111111111', 'a', 'epub', 1)" >/dev/null 2>&1 &
done
wait
test "$(run -At -c 'select count(*) from public.library_books')" = 3 || { echo "parallel inserts passed the limit"; exit 1; }
echo "database tests passed"
