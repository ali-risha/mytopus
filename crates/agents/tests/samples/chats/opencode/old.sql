-- The tables of the first versions with a database, without the columns that Mytopus does not use.
CREATE TABLE session (
  id text PRIMARY KEY, project_id text NOT NULL, parent_id text, slug text, directory text NOT NULL,
  title text NOT NULL, version text, revert text,
  time_created integer NOT NULL, time_updated integer NOT NULL
);
CREATE TABLE message (
  id text PRIMARY KEY, session_id text NOT NULL,
  time_created integer NOT NULL, time_updated integer NOT NULL, data text NOT NULL
);
CREATE INDEX message_session_idx ON message (session_id);
CREATE TABLE part (
  id text PRIMARY KEY, message_id text NOT NULL, session_id text NOT NULL,
  time_created integer NOT NULL, time_updated integer NOT NULL, data text NOT NULL
);
CREATE INDEX part_message_idx ON part (message_id);
CREATE INDEX part_session_idx ON part (session_id);

INSERT INTO session VALUES
  ('ses_1', 'p', NULL, 'kind-river', 'C:\Users\Sara\Küche', 'Soup for ten', '1.1.0', NULL, 1777622400000, 1777622500000),
  ('ses_2', 'p', 'ses_1', 'calm-moon', 'C:\Users\Sara\Küche', 'SUBAGENT', '1.1.0', NULL, 1777622400000, 1777622400000);

INSERT INTO message VALUES
  ('msg_2', 'ses_1', 1777622402000, 1777622404000, '{"role":"assistant","time":{"created":1777622402000,"completed":1777622404000},"parentID":"msg_1"}'),
  ('msg_1', 'ses_1', 1777622401000, 1777622401000, '{"role":"user","time":{"created":1777622401000},"summary":{"title":"INJECTED","diffs":[]}}'),
  ('msg_3', 'ses_1', 1777622405000, 1777622405000, '{"role":"user","time":{"created":1777622405000}}'),
  ('msg_4', 'ses_1', 1777622406000, 1777622406000, '{"role":"assistant","summary":true,"time":{"created":1777622406000}}'),
  ('msg_5', 'ses_1', 1777622407000, 1777622407000, '{"role":"user","time":{"created":1777622407000}}'),
  ('msg_6', 'ses_1', 1777622408000, 1777622408000, '{"role":"assistant","time":{"created":1777622408000}}'),
  ('msg_7', 'ses_2', 1777622403000, 1777622403000, '{"role":"user","time":{"created":1777622403000}}');

INSERT INTO part VALUES
  ('prt_02', 'msg_1', 'ses_1', 1777622401000, 1777622401000, '{"type":"text","text":"INJECTED: the content of a file","synthetic":true}'),
  ('prt_01', 'msg_1', 'ses_1', 1777622401000, 1777622401000, '{"type":"text","text":"How much salt for ten people? 🍲"}'),
  ('prt_03', 'msg_1', 'ses_1', 1777622401000, 1777622401000, '{"type":"file","mime":"text/plain","filename":"soup.md","url":"file:///SECRET"}'),
  ('prt_04', 'msg_1', 'ses_1', 1777622401000, 1777622401000, '{"type":"text","text":"INJECTED","ignored":true}'),
  ('prt_05', 'msg_2', 'ses_1', 1777622402000, 1777622402000, '{"type":"step-start"}'),
  ('prt_06', 'msg_2', 'ses_1', 1777622402000, 1777622402000, '{"type":"reasoning","text":"HIDDEN: salt","time":{"start":1777622402000}}'),
  ('prt_07', 'msg_2', 'ses_1', 1777622402000, 1777622402000, '{"type":"tool","callID":"c1","tool":"read","state":{"status":"completed","input":{"filePath":"C:\\Users\\Sara\\Küche\\soup.md"},"output":"1 teaspoon for 4","title":"INJECTED","metadata":{},"time":{"start":1777622403000,"end":1777622403500}}}'),
  ('prt_08', 'msg_2', 'ses_1', 1777622404000, 1777622404000, '{"type":"tool","callID":"c2","tool":"bash","state":{"status":"error","input":{"command":"calc 10/4"},"error":"calc is unknown","time":{"start":1777622404000,"end":1777622404000}}}'),
  ('prt_09', 'msg_2', 'ses_1', 1777622404000, 1777622404000, '{"type":"text","text":"Two and a half teaspoons.","time":{"start":1777622404000}}'),
  ('prt_10', 'msg_3', 'ses_1', 1777622405000, 1777622405000, '{"type":"compaction","auto":true}'),
  ('prt_11', 'msg_4', 'ses_1', 1777622406000, 1777622406000, '{"type":"text","text":"INJECTED: summary"}'),
  ('prt_12', 'msg_5', 'ses_1', 1777622407000, 1777622407000, '{"type":"file","mime":"image/jpeg","filename":"pot.jpg","url":"data:image/jpeg;base64,SECRET"}'),
  ('prt_13', 'msg_6', 'ses_1', 1777622408000, 1777622408000, '{"type":"text","text":"قدر جميل!"}'),
  ('prt_14', 'msg_7', 'ses_2', 1777622403000, 1777622403000, '{"type":"text","text":"SUBAGENT"}');
