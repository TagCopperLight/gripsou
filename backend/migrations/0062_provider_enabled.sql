-- Every provider is switched on or off the same way: provider key → the admin's choice. A provider
-- with no entry follows its kind's default (`gripsou_core::provider_config::ProviderKind`): on,
-- except the AI categoriser, which the admin picks.
alter table app_settings add column provider_enabled jsonb not null default '{}';

update app_settings
   set provider_enabled = jsonb_build_object('powens', 'powens' = any(enabled_providers))
       || case when budget_ai_provider = 'jev' then '{"jev": true}'::jsonb else '{}'::jsonb end;

alter table app_settings
    drop column enabled_providers,
    drop column budget_ai_provider;

-- A fund's breakdown is given up per provider, like a price symbol, so the next provider of the
-- chain still tries the funds Boursorama has none for.
update instrument
   set meta = (meta - 'composition_status') || '{"boursorama_resolution": "unresolved"}'
 where meta->>'composition_status' = 'none';
