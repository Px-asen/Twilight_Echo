-- The same identities are loaded into the isolated source database and native SQLite probe.
INSERT INTO catalog_entities VALUES('noct-rec','recording','Glass Ensemble · Take 2','AE','source');
INSERT INTO catalog_entities VALUES('noct-work','work','Nocturne 00','AE','source');
INSERT INTO catalog_entities VALUES('noct-guest','artist','Nocturne Guest','','source');
INSERT INTO catalog_entities VALUES('noct-unauthorized','artist','Nocturne Account','','source');
WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<11)
 INSERT INTO catalog_entities SELECT printf('noct-person-%02d',i),'artist',printf('Nocturne %02d',i),'','source' FROM n;
INSERT INTO music_exploration_refs(provider,kind,id_type,value,entity_id)
 SELECT 'mb',kind,'id',id,id FROM catalog_entities WHERE id LIKE 'noct-%';
INSERT INTO catalog_memberships(owner,source_id) VALUES('library','noct-source');
INSERT INTO music_exploration_sets(id,owner_id,provider,set_key,revision,truncated,origin) VALUES('noct-credits','noct-rec','mb','credits',1,0,'provider');
INSERT INTO music_exploration_relations(id,set_id,from_id,to_id,kind,position,payload)
 SELECT 'edge:'||id,'noct-credits',id,'noct-rec','credit',0,'{"credit":{"role":"composer","rawRole":"composer","direction":"backward"}}'
 FROM catalog_entities WHERE id LIKE 'noct-person-%';
INSERT INTO music_exploration_relations VALUES('noct-written','noct-credits','noct-work','noct-rec','work_recording',0,'{}');
INSERT INTO music_exploration_relations VALUES('noct-private','noct-credits','noct-unauthorized','noct-rec','credit',0,'{"sourceProvider":"licensed","providerContext":"session","usage":{"display":true,"cache":true,"crossSource":true}}');

