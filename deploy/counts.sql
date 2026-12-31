-- The manifest a restore is checked against: exact rows per table, then the highest sync_id.
-- A superuser runs this, so nothing that the app's role could have made may stand in for a function.
SET search_path = pg_catalog, pg_temp;
SELECT format('%s %s', table_name, (xpath('/row/n/text()', query_to_xml(
           format('SELECT count(*) AS n FROM public.%I', table_name), false, true, '')))[1])
FROM information_schema.tables
WHERE table_schema = 'public' AND table_type = 'BASE TABLE'
ORDER BY table_name;
SELECT format('max_sync_id %s', coalesce(max(sync_id), 0)) FROM public.change_log;
