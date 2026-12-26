use crate::computer::*;

const ID: &str = "general";
const TEXT: &str = ".agents/AGENTS.md";

const FILES: &Files = &[
    (TEXT, "# Mine\n\nBe brief.\n"),
    (".agents/skills/mine/SKILL.md", "---\nname: mine\n---\n"),
];

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[(TEXT, "Be brief.\n", &["\n", PART, "\n"].concat())],
        &[],
        &[
            (TEXT, "# Mine\n", "# All mine\n"),
            (TEXT, "", "\n\n## More\n"),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    check_new(ID, &[(TEXT, &[PART, "\n"].concat())]);
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        TEXT,
        &[
            b"<!-- mytopus:end -->\n<!-- mytopus:start -->\n",
            b"\xc3\x28",
        ],
    );
}

#[test]
fn finds_what_is_there() {
    let mut computer = Computer::with(FILES);
    let found = ["instructions # Mine\n\nBe brief.", "skill mine: SKILL.md"];
    assert_eq!(computer.found(ID), found);
    computer.connect(ID, &wanted());
    assert_eq!(computer.found(ID), found);
}
