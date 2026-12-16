-- Run as the project owner. Set the sign-in email template to include {{ .Token }}.
create table if not exists public.library_books (
  id uuid primary key,
  user_id uuid not null references auth.users(id) on delete cascade,
  name text not null check (length(name) between 1 and 1024),
  title text not null default '',
  author text not null default '',
  format text not null check (format in ('epub','md','docx','azw3','mobi','kepub.epub','htmlz','txt')),
  size bigint not null check (size between 1 and 52428800),
  created_at timestamptz not null default now(),
  deleted_at timestamptz
);

alter table public.library_books enable row level security;
revoke all on public.library_books from public, anon, authenticated;
grant select, insert, update on public.library_books to authenticated;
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

-- Supabase enables RLS on storage.objects. Scope all four operations to this bucket.
drop policy if exists library_files on storage.objects;
create policy library_files on storage.objects for all to authenticated
  using (bucket_id = 'library' and (storage.foldername(name)) = array[(select auth.uid())::text])
  with check (bucket_id = 'library' and (storage.foldername(name)) = array[(select auth.uid())::text]
    and storage.filename(name) ~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$');
