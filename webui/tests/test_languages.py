"""Language discovery from translations/, and the rule that a language
referenced without translations behind it never breaks a page."""

import json

import pytest

import app as A


def test_discovery_skips_broken_files(tmp_path, monkeypatch):
    files = {
        'pl.json': {}, 'en.json': {}, 'pt-BR.json': {},
        'he.json': '{"language.name": "x",',  # invalid JSON
        'fr.json': '["not an object"]',
        'README.json': {},                    # not a language code
    }
    for name, content in files.items():
        (tmp_path / name).write_text(content if isinstance(content, str) else json.dumps(content))
    monkeypatch.setattr(A, '_TRANS_DIR', str(tmp_path))
    monkeypatch.setattr(A, '_TRANSLATIONS', {})
    assert A._load_translations() == ['en', 'pl', 'pt-BR']


def test_discovery_without_directory_is_english(monkeypatch):
    monkeypatch.setattr(A, '_TRANS_DIR', '/nonexistent')
    monkeypatch.setattr(A, '_TRANSLATIONS', {})
    assert A._load_translations() == ['en']


@pytest.mark.parametrize('listed', [False, True])
def test_language_without_translations_falls_back(monkeypatch, listed):
    """'he' has no translations: a stale cookie, or a cached language list
    that still names it (listed=True). Pages render, in English."""
    if listed:
        monkeypatch.setattr(A, 'SUPPORTED_LANGS', A.SUPPORTED_LANGS + ['he'])
    c = A.app.test_client()
    with c.session_transaction() as s:
        s['lang'] = 'he'
    r = c.get('/login')
    assert r.status_code == 200
    assert A._TRANSLATIONS['en']['login.username'] in r.get_data(as_text=True)
    with A.app.test_request_context():
        assert A.language_name('he') == 'he'
