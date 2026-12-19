-- A fund's breakdown names countries by ISO code and sectors by GICS key, whichever provider gave
-- it. Saved breakdowns hold one provider's French labels: dropped, so the next sync fetches them
-- again with the providers' symbols already resolved.
update instrument
   set meta = meta - 'composition'
 where meta ? 'composition';
