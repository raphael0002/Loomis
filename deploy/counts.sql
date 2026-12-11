-- The manifest a restore is checked against: exact rows per table, then the highest sync_id.
SELECT format('%s %s', table_name, (xpath('/row/n/text()', query_to_xml(
           format('SELECT count(*) AS n FROM public.%I', table_name), false, true, '')))[1])
FROM information_schema.tables
WHERE table_schema = 'public' AND table_type = 'BASE TABLE'
ORDER BY table_name;
SELECT format('max_sync_id %s', coalesce(max(sync_id), 0)) FROM change_log;
