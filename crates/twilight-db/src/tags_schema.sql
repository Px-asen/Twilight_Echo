-- Keep schema-10 tag IDs, target keys, history and the compatibility writers intact.
ALTER TABLE personal_tags ADD COLUMN name_revision INTEGER NOT NULL DEFAULT 1;
ALTER TABLE personal_tags ADD COLUMN members_revision INTEGER NOT NULL DEFAULT 0;
CREATE INDEX personal_tag_entity_tags ON personal_tag_assignments(target_key, tag_id);
INSERT INTO browse_revisions(scope, revision, updated_at) VALUES ('tags',0,0),('tagLinks',0,0);

CREATE TRIGGER tags_created AFTER INSERT ON personal_tags BEGIN
 UPDATE browse_revisions SET revision=revision+1 WHERE scope='tags';
END;
CREATE TRIGGER tags_deleted AFTER DELETE ON personal_tags BEGIN
 UPDATE browse_revisions SET revision=revision+1 WHERE scope='tags';
END;
CREATE TRIGGER tags_renamed AFTER UPDATE OF normalized_name,display_name ON personal_tags
WHEN OLD.normalized_name!=NEW.normalized_name OR OLD.display_name!=NEW.display_name BEGIN
 UPDATE personal_tags SET name_revision=OLD.name_revision+1 WHERE id=NEW.id;
 UPDATE browse_revisions SET revision=revision+1 WHERE scope='tags';
END;
CREATE TRIGGER tag_member_added AFTER INSERT ON personal_tag_assignments BEGIN
 UPDATE personal_tags SET members_revision=members_revision+1 WHERE id=NEW.tag_id;
 UPDATE browse_revisions SET revision=revision+1 WHERE scope='tags';
END;
CREATE TRIGGER tag_member_removed AFTER DELETE ON personal_tag_assignments
WHEN EXISTS(SELECT 1 FROM personal_tags WHERE id=OLD.tag_id) BEGIN
 UPDATE personal_tags SET members_revision=members_revision+1 WHERE id=OLD.tag_id;
 UPDATE browse_revisions SET revision=revision+1 WHERE scope='tags';
END;

CREATE TRIGGER tags_link_insert AFTER INSERT ON metadata_identity_links WHEN NEW.kind='recording' AND NEW.state='confirmed' BEGIN
 UPDATE browse_revisions SET revision=revision+1 WHERE scope='tagLinks';
END;
CREATE TRIGGER tags_link_update AFTER UPDATE ON metadata_identity_links WHEN NEW.kind='recording' AND (OLD.state='confirmed' OR NEW.state='confirmed')
 AND (OLD.state IS NOT NEW.state OR OLD.revision!=NEW.revision OR OLD.target_id IS NOT NEW.target_id) BEGIN
 UPDATE browse_revisions SET revision=revision+1 WHERE scope='tagLinks';
END;
CREATE TRIGGER tags_link_delete AFTER DELETE ON metadata_identity_links WHEN OLD.kind='recording' AND OLD.state='confirmed' BEGIN
 UPDATE browse_revisions SET revision=revision+1 WHERE scope='tagLinks';
END;
-- Last source receipt; separate from the live values so a subsequent import cannot undo a native edit.
CREATE TABLE tag_import_baselines(origin TEXT NOT NULL,id TEXT NOT NULL, snapshot TEXT NOT NULL,PRIMARY KEY(origin,id)) STRICT;

-- Exact participation for work/person references. Imported provider observations remain
-- distinct from native tag membership; default local context cannot expose account-bound rows.
CREATE TABLE music_exploration_sets(id TEXT PRIMARY KEY, owner_id TEXT NOT NULL,provider TEXT NOT NULL,set_key TEXT NOT NULL,revision INTEGER NOT NULL,truncated INTEGER NOT NULL,origin TEXT NOT NULL, UNIQUE(owner_id,provider,set_key)) STRICT;
CREATE TABLE music_exploration_relations(id TEXT PRIMARY KEY,set_id TEXT NOT NULL,from_id TEXT NOT NULL,to_id TEXT NOT NULL,kind TEXT NOT NULL,position INTEGER NOT NULL,payload TEXT NOT NULL) STRICT;
CREATE INDEX music_exploration_relations_to ON music_exploration_relations(to_id,kind,from_id);
CREATE INDEX music_exploration_relations_from ON music_exploration_relations(from_id,kind,to_id);
