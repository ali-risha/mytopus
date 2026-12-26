-- The tables of the newest version, without the columns that Mytopus does not use.
CREATE TABLE session_v2 (
  id text PRIMARY KEY, project_id text NOT NULL, parent_id text, fork_session_id text,
  directory text NOT NULL, title text NOT NULL, revert text,
  time_created integer NOT NULL, time_updated integer NOT NULL, time_archived integer
);
CREATE TABLE session_message (
  id text PRIMARY KEY, session_id text NOT NULL, type text NOT NULL, seq integer NOT NULL,
  time_created integer NOT NULL, time_updated integer NOT NULL, data text NOT NULL
);
CREATE UNIQUE INDEX session_message_seq ON session_message (session_id, seq);
CREATE TABLE session_part (
  message_id text NOT NULL, session_id text NOT NULL, ordinal integer NOT NULL, type text NOT NULL,
  call_id text, time_created integer NOT NULL, time_updated integer NOT NULL, data text NOT NULL,
  PRIMARY KEY (message_id, ordinal)
);

INSERT INTO session_v2 VALUES
  ('s1', 'p', NULL, NULL, '/home/sara/Kino', 'Filme am Freitag', '{"messageID":"m09"}', 1777622400000, 1777622500000, NULL),
  ('s2', 'p', 's1', NULL, '/home/sara/Kino', 'SUBAGENT', NULL, 1777622400000, 1777622400000, NULL),
  ('s3', 'p', NULL, NULL, '/home/sara/Kino', 'never used', NULL, 1777622400000, 1777622400000, NULL);

-- Not in their order.
INSERT INTO session_message VALUES
  ('m09', 's1', 'user', 9, 1777622490000, 1777622490000, '{"text":"UNDONE: another question"}'),
  ('m10', 's1', 'assistant', 10, 1777622491000, 1777622491000, '{"content":[{"type":"text","text":"UNDONE"}]}'),
  ('m02', 's1', 'user', 2, 1777622401000, 1777622401000, '{"text":"Welche Filme laufen heute? 🎬","files":[],"agents":[]}'),
  ('m01', 's1', 'system', 1, 1777622400000, 1777622400000, '{"text":"INJECTED: instructions"}'),
  ('m03', 's1', 'synthetic', 3, 1777622401000, 1777622401000, '{"text":"INJECTED: reminder"}'),
  ('m04', 's1', 'assistant', 4, 1777622402000, 1777622405000, '{"agent":"build","content":[]}'),
  ('m05', 's1', 'shell', 5, 1777622406000, 1777622406000, '{"command":"date","status":"completed","exit":0,"output":{"output":"Fri May 1"}}'),
  ('m06', 's1', 'compaction', 6, 1777622407000, 1777622407000, '{"summary":"INJECTED: summary"}'),
  ('m07', 's1', 'user', 7, 1777622408000, 1777622408000, '{"text":"","files":[{"uri":"data:image/png;base64,SECRET","mime":"image/png","name":"a.png"}]}'),
  ('m08', 's1', 'assistant', 8, 1777622409000, 1777622409000, '{"content":[{"type":"text","text":"Das ist ein Kinoplakat. عرض اليوم"}]}'),
  ('n01', 's2', 'user', 1, 1777622400000, 1777622400000, '{"text":"SUBAGENT"}');

INSERT INTO session_part VALUES
  ('m04', 's1', 3, 'tool', 'c1', 1777622404000, 1777622404000, '{"type":"tool","id":"c1","name":"bash","state":{"status":"error","input":{"command":"curl kino.example"},"error":{"message":"no network"}},"time":{"start":1777622404000}}'),
  ('m04', 's1', 1, 'text', NULL, 1777622402000, 1777622402000, '{"type":"text","text":"Ich schaue nach."}'),
  ('m04', 's1', 0, 'reasoning', NULL, 1777622402000, 1777622402000, '{"type":"reasoning","text":"HIDDEN: a film"}'),
  ('m04', 's1', 2, 'tool', 'c1', 1777622403000, 1777622403000, '{"type":"tool","id":"c1","name":"read","state":{"status":"completed","input":{"filePath":"/home/sara/Kino/heute.txt"},"content":[{"type":"text","text":"Metropolis, 20 Uhr"},{"type":"file","uri":"SECRET","mime":"image/png"}]}}'),
  ('m04', 's1', 4, 'tool', 'c2', 1777622405000, 1777622405000, '{"type":"tool","id":"c2","name":"webfetch","state":{"status":"running","input":{"url":"https://kino.example"}}}');
