import ranker_lab


def c(name, role="link"):
    return {"name": name, "role": role}


def test_a_phrase_that_fits_two_controls_is_ambiguous():
    t = c("Follow us on Instagram")
    assert ranker_lab.label("follow us on", t, [t, c("Follow us on X")]) == "ambiguous"


def test_an_exact_name_is_clean_even_when_a_longer_name_holds_it():
    t = c("Okta Platform")
    assert ranker_lab.label("okta platform", t, [t, c("Okta Platform Status")]) == "clean"


def test_two_controls_with_one_name_are_ambiguous():
    t = c("Governance Console")
    assert ranker_lab.label("governance console", t, [t, c("Governance Console")]) == "ambiguous"


def test_a_heading_with_the_phrase_does_not_make_it_ambiguous():
    t = c("Build")
    assert ranker_lab.label("build", t, [t, c("Build tools", "heading")]) == "clean"


def test_filler_words_do_not_count():
    assert ranker_lab.content(ranker_lab.words("click the Sign up link")) == ["sign", "up"]
