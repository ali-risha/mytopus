-- The tables of a recent version, without most of the columns that Mytopus does not use.
CREATE TABLE sessions (
  id TEXT PRIMARY KEY, source TEXT NOT NULL, user_id TEXT, model TEXT, model_config TEXT,
  system_prompt TEXT, parent_session_id TEXT, started_at REAL NOT NULL, ended_at REAL,
  end_reason TEXT, message_count INTEGER DEFAULT 0, cwd TEXT, title TEXT, last_activity_at REAL,
  archived INTEGER DEFAULT 0, hidden INTEGER DEFAULT 0, transcript_revision INTEGER DEFAULT 0
);
CREATE TABLE messages (
  id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, role TEXT NOT NULL,
  content TEXT, tool_call_id TEXT, tool_calls TEXT, tool_name TEXT, timestamp REAL NOT NULL,
  reasoning TEXT, reasoning_content TEXT, observed INTEGER DEFAULT 0,
  _compressed_summary INTEGER DEFAULT 0, active INTEGER NOT NULL DEFAULT 1,
  compacted INTEGER NOT NULL DEFAULT 0, api_content TEXT, display_kind TEXT,
  display_metadata TEXT, message_uid TEXT
);
CREATE INDEX idx_messages_session ON messages(session_id, timestamp);

INSERT INTO sessions(id, source, system_prompt, started_at, cwd, title, last_activity_at, transcript_revision)
VALUES ('20260501_080000_ab12', 'telegram', 'INJECTED: instructions', 1777622400.25, '/home/sara/Garten',
        'Rosen im Mai', 1777622500.5, 12);

INSERT INTO sessions(id, source, started_at, title, hidden) VALUES ('secret', 'telegram', 1777622400, 'SUBAGENT', 1);
INSERT INTO messages(session_id, role, content, timestamp) VALUES ('secret', 'user', 'SUBAGENT', 1777622400);

INSERT INTO messages(session_id, role, content, tool_call_id, tool_calls, tool_name, timestamp, reasoning, active, compacted, message_uid, api_content) VALUES
  ('20260501_080000_ab12', 'system', 'INJECTED: instructions', NULL, NULL, NULL, 1777622400.5, NULL, 0, 1, 'u0', NULL),
  -- Replaced by the summary further below, but still a part of the chat.
  ('20260501_080000_ab12', 'user', '[Replying to: "INJECTED"]' || char(10, 10) || 'When do I cut roses? 🌹', NULL, NULL, NULL, 1777622401.5, NULL, 0, 1, 'u1', 'INJECTED: with memory'),
  ('20260501_080000_ab12', 'assistant', 'I will look it up.', NULL, '[{"id":"call_1","type":"function","function":{"name":"web_search","arguments":"{\"query\":\"cut roses\"}"}}]', NULL, 1777622402.5, 'HIDDEN: spring', 0, 1, 'u2', NULL),
  ('20260501_080000_ab12', 'tool', '{"output":"in March","exit_code":0,"error":null}', 'call_1', NULL, 'web_search', 1777622403.5, NULL, 0, 1, 'u3', NULL),
  ('20260501_080000_ab12', 'assistant', 'In March, before they grow.', NULL, NULL, NULL, 1777622404.5, 'HIDDEN: March', 0, 1, 'u4', NULL),
  -- The person took these back.
  ('20260501_080000_ab12', 'user', 'UNDONE: and tulips?', NULL, NULL, NULL, 1777622405.5, NULL, 0, 0, 'u5', NULL),
  ('20260501_080000_ab12', 'assistant', 'UNDONE: never', NULL, NULL, NULL, 1777622406.5, NULL, 0, 0, 'u6', NULL);

INSERT INTO messages(session_id, role, content, timestamp, _compressed_summary, message_uid) VALUES
  ('20260501_080000_ab12', 'user', '[CONTEXT COMPACTION — REFERENCE ONLY] INJECTED: summary', 1777622407.5, 1, 'u7');
-- What was kept is stored a second time.
INSERT INTO messages(session_id, role, content, timestamp, message_uid) VALUES
  ('20260501_080000_ab12', 'assistant', 'In March, before they grow.', 1777622404.5, 'u4');

INSERT INTO messages(session_id, role, content, timestamp, observed, display_kind, display_metadata, message_uid) VALUES
  ('20260501_080000_ab12', 'user', '[Bob] INJECTED: hi all', 1777622408.5, 1, NULL, NULL, 'u8'),
  ('20260501_080000_ab12', 'user', 'INJECTED: a process ended', 1777622409.5, 0, 'internal_notification', NULL, 'u9'),
  ('20260501_080000_ab12', 'user', 'INJECTED: for the model', 1777622410.5, 0, NULL, '{"model_only":true}', 'u10'),
  ('20260501_080000_ab12', 'user', 'INJECTED: a notice', 1777622411.5, 0, 'other', '{"presentation":"notice"}', 'u11'),
  ('20260501_080000_ab12', 'user', '[OUT-OF-BAND USER MESSAGE — INJECTED]' || char(10) || 'Only the red ones' || char(10) || '[/OUT-OF-BAND USER MESSAGE]', 1777622412.5, 0, 'steer', '{"presentation":"user"}', 'u12'),
  ('20260501_080000_ab12', 'assistant', '<think>HIDDEN</think>حسنًا، الحمراء فقط.', 1777622413.5, 0, NULL, NULL, 'u13'),
  ('20260501_080000_ab12', 'user', char(0) || 'json:[{"type":"image_url","image_url":{"url":"data:image/png;base64,SECRET"}}]', 1777622414.5, 0, NULL, NULL, 'u14'),
  ('20260501_080000_ab12', 'user', char(0) || 'json:[{"type":"text","text":"Is this one red?"},{"type":"image_url","image_url":{"url":"SECRET"}}]', 1777622415.5, 0, NULL, NULL, 'u15'),
  ('20260501_080000_ab12', 'assistant', '(empty)', 1777622416.5, 0, NULL, NULL, 'u16');
