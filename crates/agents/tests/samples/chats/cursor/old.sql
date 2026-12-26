-- The large database of the app in 2024 and 2025. The list of all chats is one JSON object.
CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);

INSERT INTO ItemTable VALUES
  ('composer.composerHeaders', '{"allComposers":[
      {"type":"head","composerId":"c1","name":"Bücherregal","createdAt":1746086400000,"lastUpdatedAt":1746086500000,"trackedGitRepos":[{"repoPath":"/home/sara/Holz"}]},
      {"type":"head","composerId":"c4","name":"SUBAGENT"}
    ]}');

INSERT INTO cursorDiskKV VALUES
  -- From 2025: one entry for each message.
  ('composerData:c1', '{"composerId":"c1","name":"Regal","subagentComposerIds":["c4"],"fullConversationHeadersOnly":[{"bubbleId":"b1","type":1},{"bubbleId":"b2","type":2}]}'),
  ('bubbleId:c1:b2', '{"type":2,"bubbleId":"b2","text":"Four boards. أربعة ألواح","timingInfo":{"clientStartTime":1746086402000.5},"isThought":false}'),
  ('bubbleId:c1:b1', '{"type":1,"bubbleId":"b1","text":"How many boards does the shelf need?","timingInfo":{"clientStartTime":1746086401000}}'),
  -- From 2024: all messages in the chat itself, and the uses of tools beside them.
  ('composerData:c2', '{"composerId":"c2","name":"Paint","createdAt":1730448000000,"capabilities":[
      {"type":15,"data":{"bubbleDataMap":"{\"b2\":{\"tool\":5,\"name\":\"read_file\",\"status\":\"completed\",\"rawArgs\":\"{\\\"path\\\":\\\"colors.txt\\\"}\",\"result\":\"{\\\"contents\\\":\\\"blue, green\\\"}\"}}"}},
      {"type":19,"data":{"bubbleDataMap":"{\"b2\":{\"name\":\"PROGRAM\"}}"}}
    ],"conversation":[
      {"type":1,"bubbleId":"b1","text":"Which colors do we have? 🎨"},
      {"type":2,"bubbleId":"b2","text":"I will look."},
      {"type":2,"bubbleId":"b3","text":"Blue and green."},
      {"type":7,"bubbleId":"b4","text":"PROGRAM"}
    ]}'),
  ('composerData:c3', '{"composerId":"c3","subagentInfo":{"parentComposerId":"c1"},"conversation":[{"type":1,"bubbleId":"b1","text":"SUBAGENT"}]}'),
  ('composerData:c4', '{"composerId":"c4","conversation":[{"type":1,"bubbleId":"b1","text":"SUBAGENT"}]}'),
  -- Without any list of its messages.
  ('composerData:c5', '{"composerId":"c5"}'),
  ('bubbleId:c5:z', '{"type":1,"bubbleId":"z","text":"first"}'),
  ('bubbleId:c5:a', '{"type":2,"bubbleId":"a","text":"second"}'),
  ('composerData:c6', '{"composerId":"c6","conversation":[]}');
