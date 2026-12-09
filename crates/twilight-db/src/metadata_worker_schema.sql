-- Native graph and queue receipts. Keep imported catalog_state as the legacy replication baseline.
CREATE TABLE music_exploration_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL, credit_cursor INTEGER NOT NULL DEFAULT 0) STRICT;
INSERT INTO music_exploration_state(id,revision) VALUES(1,0);
CREATE INDEX music_exploration_sets_owner ON music_exploration_sets(owner_id,id);
INSERT INTO browse_revisions(scope,revision,updated_at) VALUES('metadataTasks',0,0);
CREATE TRIGGER metadata_graph_refs_insert AFTER INSERT ON music_exploration_refs BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog','preferences');
END;
CREATE TRIGGER metadata_graph_refs_update AFTER UPDATE ON music_exploration_refs BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog','preferences');
END;
CREATE TRIGGER metadata_graph_refs_delete AFTER DELETE ON music_exploration_refs BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog','preferences');
END;
CREATE TRIGGER metadata_graph_sets_insert AFTER INSERT ON music_exploration_sets BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog');
END;
CREATE TRIGGER metadata_graph_sets_update AFTER UPDATE ON music_exploration_sets BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog');
END;
CREATE TRIGGER metadata_graph_sets_delete AFTER DELETE ON music_exploration_sets BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog');
END;
CREATE TRIGGER metadata_graph_relations_insert AFTER INSERT ON music_exploration_relations BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog');
END;
CREATE TRIGGER metadata_graph_relations_update AFTER UPDATE ON music_exploration_relations BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog');
END;
CREATE TRIGGER metadata_graph_relations_delete AFTER DELETE ON music_exploration_relations BEGIN
  UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;
  UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog');
END;
