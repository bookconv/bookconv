-- Synced library. Run as the project owner, then run abuse.sql.
create table if not exists public.library_books (
  id uuid primary key,
  user_id uuid not null references auth.users(id) on delete cascade,
  name text not null check (length(name) between 1 and 1024),
  title text not null default '' check (length(title) <= 1024),
  author text not null default '' check (length(author) <= 1024),
  format text not null check (format in ('epub','md','docx','azw3','mobi','kepub.epub','htmlz','txt')),
  size bigint not null check (size between 1 and 52428800),
  created_at timestamptz not null default now(),
  deleted_at timestamptz,
  added_at timestamptz not null default now(),
  uploaded_at timestamptz
);
create index if not exists library_books_user on public.library_books (user_id, id);

-- The limits for each person, and for the whole site. Supabase's free plan
-- includes 1 GB of files, so raise total_bytes only with a larger plan.
create table if not exists public.library_limits (
  only_row boolean primary key default true check (only_row),
  max_books int not null default 200,
  max_bytes bigint not null default 100000000,
  max_added_per_day int not null default 300,
  total_bytes bigint not null default 900000000
);
insert into public.library_limits default values on conflict do nothing;
alter table public.library_limits enable row level security;
revoke all on public.library_limits from public, anon, authenticated;

-- What the stored files really take up, whatever size the browser claimed.
create or replace function public.library_stored(person uuid) returns bigint
language sql stable security definer set search_path = '' as $$
  select coalesce(sum((metadata ->> 'size')::bigint), 0)::bigint from storage.objects
  where bucket_id = 'library' and (person is null or name like person::text || '/%')
$$;

create or replace function public.library_usage() returns jsonb
language sql stable security definer set search_path = '' as $$
  select jsonb_build_object(
    'books', (select count(*) from public.library_books where user_id = auth.uid() and deleted_at is null),
    'bytes', greatest(public.library_stored(auth.uid()),
      (select coalesce(sum(size), 0) from public.library_books where user_id = auth.uid() and deleted_at is null)),
    'max_books', max_books, 'max_bytes', max_bytes)
  from public.library_limits where auth.uid() is not null
$$;

create or replace function public.library_check() returns trigger
language plpgsql security definer set search_path = '' as $$
declare
  limits public.library_limits;
  books int;
  bytes bigint;
  today int;
begin
  if tg_op = 'UPDATE' then
    -- Once added, a book can only be deleted, and it stays deleted.
    if new.deleted_at is not null and old.deleted_at is null then
      old.deleted_at := now();
    end if;
    -- Browsers have no right to set this column; library_uploaded does.
    old.uploaded_at := new.uploaded_at;
    return old;
  end if;

  new.added_at := now();
  new.uploaded_at := null;
  -- This trigger also runs when an insert turns out to be an update.
  if exists (select from public.library_books where id = new.id) then return new; end if;
  -- One at a time for each person, so that parallel requests cannot pass together.
  perform pg_advisory_xact_lock(hashtextextended('library:' || new.user_id, 0));
  select * into limits from public.library_limits;
  select count(*) filter (where deleted_at is null), coalesce(sum(size) filter (where deleted_at is null), 0),
      count(*) filter (where added_at > now() - interval '1 day')
    into books, bytes, today from public.library_books where user_id = new.user_id;
  if today >= limits.max_added_per_day then raise exception 'too_many_uploads'; end if;
  if new.deleted_at is null and (books >= limits.max_books
      or greatest(bytes, public.library_stored(new.user_id)) + new.size > limits.max_bytes
      or public.library_stored(null) + new.size > limits.total_bytes) then
    raise exception 'library_full';
  end if;
  return new;
end $$;
drop trigger if exists library_check on public.library_books;
create trigger library_check before insert or update on public.library_books
  for each row execute function public.library_check();

-- Marks a book as complete once its whole file is stored.
create or replace function public.library_uploaded(book uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  if not exists (select from public.library_books b join storage.objects o
      on o.bucket_id = 'library' and o.name = b.user_id || '/' || b.id and (o.metadata ->> 'size')::bigint = b.size
      where b.id = book and b.user_id = auth.uid() and b.deleted_at is null) then
    raise exception 'incomplete_upload';
  end if;
  update public.library_books set uploaded_at = coalesce(uploaded_at, now()) where id = book and user_id = auth.uid();
end $$;

alter table public.library_books enable row level security;
revoke all on public.library_books from public, anon, authenticated;
grant select on public.library_books to authenticated;
grant insert (id, user_id, name, title, author, format, size, created_at, deleted_at),
  update (id, user_id, name, title, author, format, size, created_at, deleted_at) on public.library_books to authenticated;
drop policy if exists library_read on public.library_books;
create policy library_read on public.library_books for select to authenticated
  using (user_id = (select auth.uid()));
drop policy if exists library_insert on public.library_books;
create policy library_insert on public.library_books for insert to authenticated
  with check (user_id = (select auth.uid()));
drop policy if exists library_update on public.library_books;
create policy library_update on public.library_books for update to authenticated
  using (user_id = (select auth.uid()))
  with check (user_id = (select auth.uid()));

insert into storage.buckets (id, name, public, file_size_limit)
values ('library', 'library', false, 52428800)
on conflict (id) do update set public = false, file_size_limit = excluded.file_size_limit;

-- A file can be stored only for a book that was added first and is not finished.
create or replace function public.library_awaits(path text) returns boolean
language sql stable security definer set search_path = '' as $$
  select exists (select from public.library_books b, public.library_limits l
    where b.user_id = auth.uid() and path = b.user_id || '/' || b.id
      and b.deleted_at is null and b.uploaded_at is null
      and public.library_stored(b.user_id) < l.max_bytes and public.library_stored(null) < l.total_bytes)
$$;

drop policy if exists library_files on storage.objects;
drop policy if exists library_files_read on storage.objects;
create policy library_files_read on storage.objects for select to authenticated
  using (bucket_id = 'library' and (storage.foldername(name)) = array[(select auth.uid())::text]);
drop policy if exists library_files_delete on storage.objects;
create policy library_files_delete on storage.objects for delete to authenticated
  using (bucket_id = 'library' and (storage.foldername(name)) = array[(select auth.uid())::text]);
drop policy if exists library_files_add on storage.objects;
create policy library_files_add on storage.objects for insert to authenticated
  with check (bucket_id = 'library' and public.library_awaits(name));
drop policy if exists library_files_retry on storage.objects;
create policy library_files_retry on storage.objects for update to authenticated
  using (bucket_id = 'library' and (storage.foldername(name)) = array[(select auth.uid())::text])
  with check (bucket_id = 'library' and public.library_awaits(name));

revoke all on function public.library_stored(uuid), public.library_usage(), public.library_check(),
  public.library_uploaded(uuid), public.library_awaits(text) from public, anon, authenticated;
grant execute on function public.library_usage(), public.library_uploaded(uuid), public.library_awaits(text) to authenticated;
