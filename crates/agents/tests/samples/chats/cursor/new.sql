-- The large database of the app since 2026, with a table that lists all chats.
CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
CREATE TABLE composerHeaders (
  composerId TEXT PRIMARY KEY, createdAt INTEGER, lastUpdatedAt INTEGER, isArchived INTEGER,
  isSubagent INTEGER, value TEXT
);

INSERT INTO ItemTable VALUES ('cursorAuth/accessToken', 'SECRET');

INSERT INTO composerHeaders VALUES
  ('c1', 1777622400000, 1777622500000, 0, 0, '{"name":"Wale im Norden","workspaceIdentifier":{"id":"w","uri":{"fsPath":"/home/sara/Norden","scheme":"file"}}}'),
  ('c2', 1777622400000, 1777622500000, 0, 1, '{"name":"SUBAGENT"}'),
  ('c3', 1777622400000, 1777622500000, 0, 0, '{"name":"never used","isDraft":true}');

INSERT INTO cursorDiskKV VALUES
  ('composerData:c1', '{"_v":14,"composerId":"c1","createdAt":1777622400000,"conversationState":"SECRET","fullConversationHeadersOnly":[
      {"bubbleId":"b01","type":1},
      {"bubbleId":"b02","type":2,"grouping":{"isRenderable":true}},
      {"bubbleId":"b03","type":2},
      {"bubbleId":"b04","type":2},
      {"bubbleId":"b05","type":2},
      {"bubbleId":"b06","type":2},
      {"bubbleId":"b07","type":1},
      {"bubbleId":"b08","type":2,"grouping":{"isRenderable":false}},
      {"bubbleId":"b09","type":1},
      {"bubbleId":"b01","type":1}
    ]}'),
  ('composerConvHeaders:c1:00000001', '[{"bubbleId":"b10","type":2},{"bubbleId":"b11","type":1}]'),
  ('composerConvHeaders:c1:00000002', '{"headers":[{"bubbleId":"b12","type":2},{"bubbleId":"gone","type":2}]}'),
  ('composerData:c2', '{"composerId":"c2","fullConversationHeadersOnly":[{"bubbleId":"b01","type":1}]}'),
  ('composerData:c3', '{"composerId":"c3","fullConversationHeadersOnly":[]}'),
  ('composerData:damaged', '{"composerId":'),
  ('checkpointId:c1:x', '{"files":["SECRET"]}'),
  ('messageRequestContext:c1:b01', '{"cursorRules":["INJECTED"]}'),
  ('agentKv:blob:00', '{"role":"system","content":"INJECTED"}'),
  ('bubbleId:c2:b01', '{"type":1,"bubbleId":"b01","text":"SUBAGENT"}');

-- Not in their order, and one that the person took back.
INSERT INTO cursorDiskKV VALUES
  ('bubbleId:c1:b99', '{"type":1,"bubbleId":"b99","text":"UNDONE","createdAt":"2026-05-01T08:05:00.000Z"}'),
  ('bubbleId:c1:b11', '{"type":1,"bubbleId":"b11","text":"شكرا","createdAt":"2026-05-01T08:00:11.000Z"}'),
  ('bubbleId:c1:b12', '{"type":2,"bubbleId":"b12","text":"","createdAt":"2026-05-01T08:00:12.000Z","toolFormerData":{"tool":15,"name":"read_file_v2","toolCallId":"t4","status":"running","params":"{\"targetFile\":\"plan.md\"}"}}'),
  ('bubbleId:c1:b01', CAST('{"type":1,"bubbleId":"b01","text":"Where can we see whales? 🐋","createdAt":"2026-05-01T08:00:01.000Z","workspaceUris":["file:///elsewhere"],"context":{"cursorRules":["INJECTED"]}}' AS BLOB)),
  ('bubbleId:c1:b02', '{"type":2,"bubbleId":"b02","capabilityType":30,"text":"","thinking":{"text":"HIDDEN","signature":"SECRET"},"allThinkingBlocks":[{"text":"HIDDEN"}],"createdAt":"2026-05-01T08:00:02.000Z"}'),
  ('bubbleId:c1:b03', '{"type":2,"bubbleId":"b03","text":"I will look it up.","createdAt":"2026-05-01T08:00:03.000Z","toolFormerData":{"additionalData":{}}}'),
  ('bubbleId:c1:b04', '{"type":2,"bubbleId":"b04","text":"","createdAt":"2026-05-01T08:00:04.000Z","toolFormerData":{"tool":18,"name":"web_search","toolCallId":"t1","status":"completed","params":"{\"query\":\"whales in Norway\"}","result":"{\"output\":\"Andenes, all year\"}"}}'),
  ('bubbleId:c1:b05', '{"type":2,"bubbleId":"b05","text":"","createdAt":"2026-05-01T08:00:05.000Z","toolFormerData":{"tool":15,"name":"run_terminal_command_v2","toolCallId":"t2","status":"error","params":"{\"command\":\"weather\"}","error":"{\"clientVisibleErrorMessage\":\"weather is unknown\",\"modelVisibleErrorMessage\":\"INJECTED\"}"}}'),
  ('bubbleId:c1:b06', '{"type":2,"bubbleId":"b06","text":"","createdAt":"2026-05-01T08:00:06.000Z","toolFormerData":{"tool":38,"name":"edit_file_v2","toolCallId":"t3","status":"cancelled","params":"","rawArgs":"{\"path\":\"plan.md\"}"}}'),
  ('bubbleId:c1:b07', '{"type":1,"bubbleId":"b07","text":"PROGRAM: go on","isNudge":true,"createdAt":"2026-05-01T08:00:07.000Z"}'),
  ('bubbleId:c1:b08', '{"type":2,"bubbleId":"b08","text":"PROGRAM","createdAt":"2026-05-01T08:00:08.000Z"}'),
  ('bubbleId:c1:b09', '{"type":1,"bubbleId":"b09","text":"","images":[{"data":"SECRET","dimension":{}}],"createdAt":"2026-05-01T08:00:09.000Z"}'),
  ('bubbleId:c1:b10', '{"type":2,"bubbleId":"b10","text":"Das ist ein Pottwal.","createdAt":"2026-05-01T08:00:10.000Z"}');
