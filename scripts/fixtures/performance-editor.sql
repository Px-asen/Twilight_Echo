INSERT INTO catalog_entities VALUES('twin-rec','recording','Glass Ensemble · Take 2','AE','source');
INSERT INTO music_exploration_refs VALUES('mb','recording','id','twin-rec','twin-rec');
INSERT INTO catalog_memberships(owner,source_id) VALUES('library','twin-source');

WITH RECURSIVE n(i) AS(VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<12)
 INSERT INTO catalog_entities SELECT printf('cache-rec-%02d',i),'recording',printf('Glass Vault %02d',i),'Archive','source' FROM n;
INSERT INTO music_exploration_refs SELECT 'mb','recording','id',id,id FROM catalog_entities WHERE id LIKE 'cache-rec-%';
