-- The tables of an early version, without some of the columns that Mytopus does not use.
CREATE TABLE sessions (
  id TEXT PRIMARY KEY, source TEXT NOT NULL, user_id TEXT, model TEXT, model_config TEXT,
  system_prompt TEXT, parent_session_id TEXT, started_at REAL NOT NULL, ended_at REAL,
  end_reason TEXT, message_count INTEGER DEFAULT 0, title TEXT
);
CREATE TABLE messages (
  id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL REFERENCES sessions(id),
  role TEXT NOT NULL, content TEXT, tool_call_id TEXT, tool_calls TEXT, tool_name TEXT,
  timestamp REAL NOT NULL, token_count INTEGER, finish_reason TEXT, reasoning TEXT
);
CREATE INDEX idx_messages_session ON messages(session_id, timestamp);

-- One chat in two sessions, and a subagent that ran during the first one.
INSERT INTO sessions(id, source, parent_session_id, started_at, ended_at, end_reason, title) VALUES
  ('a1', 'cli', NULL, 1777622400, 1777622500, 'compression', 'Moving house'),
  ('a2', 'cli', 'a1', 1777622501, NULL, NULL, 'Moving house #2'),
  ('helper', 'cli', 'a1', 1777622420, 1777622430, NULL, NULL);

INSERT INTO messages(session_id, role, content, tool_call_id, tool_calls, tool_name, timestamp, reasoning) VALUES
  ('a1', 'session_meta', 'INJECTED', NULL, NULL, NULL, 1777622400, NULL),
  ('a1', 'user', 'We move in June 📦', NULL, NULL, NULL, 1777622401, NULL),
  ('a1', 'assistant', '', NULL, '[{"id":"c1","type":"function","function":{"name":"terminal","arguments":"{\"command\":\"cal 6\"}"}}]', NULL, 1777622402, 'HIDDEN'),
  ('a1', 'tool', '{"output":"June 2026","exit_code":0}', 'c1', NULL, 'terminal', 1777622403, NULL),
  ('a1', 'assistant', 'June has four weekends.', NULL, NULL, NULL, 1777622404, NULL),
  ('a1', 'user', 'yes', NULL, NULL, NULL, 1777622405, NULL),
  ('a1', 'assistant', 'Which one?', NULL, NULL, NULL, 1777622406, NULL),
  ('helper', 'user', 'SUBAGENT: find boxes', NULL, NULL, NULL, 1777622421, NULL),
  -- The second session begins with copies and a summary.
  ('a2', 'user', 'We move in June 📦', NULL, NULL, NULL, 1777622501, NULL),
  ('a2', 'assistant', '[CONTEXT COMPACTION] INJECTED: summary', NULL, NULL, NULL, 1777622501, NULL),
  ('a2', 'assistant', '', NULL, '[{"id":"c1","type":"function","function":{"name":"terminal","arguments":"{}"}}]', NULL, 1777622501, NULL),
  ('a2', 'tool', 'INJECTED: old output was removed', 'c1', NULL, 'terminal', 1777622501, NULL),
  ('a2', 'user', 'yes', NULL, NULL, NULL, 1777622501, NULL),
  ('a2', 'assistant', 'Which one?', NULL, NULL, NULL, 1777622501, NULL),
  ('a2', 'user', '[Your active task list was preserved across context compression]' || char(10) || 'INJECTED', NULL, NULL, NULL, 1777622501, NULL),
  ('a2', 'user', 'السبت الأول', NULL, NULL, NULL, 1777622510, NULL),
  ('a2', 'assistant', 'Shall I order boxes?', NULL, NULL, NULL, 1777622511, NULL),
  -- The same word as before, but typed again.
  ('a2', 'user', 'yes', NULL, NULL, NULL, 1777622512, NULL);
