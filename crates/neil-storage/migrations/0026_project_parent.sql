-- Nested projects: NULL parent = top level (docs/design/tui/05-lanes.md, L2).
ALTER TABLE project ADD COLUMN parent_id INTEGER REFERENCES project(id) ON DELETE CASCADE;
CREATE INDEX project_by_parent ON project(parent_id);
