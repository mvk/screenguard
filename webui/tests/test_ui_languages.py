"""UI_LANGUAGES / UI_DEFAULT_LANGUAGE, and languages named without a file."""

import os
import pytest
import app as A

INSTALLED = ['en', 'de', 'hu', 'pl']


@pytest.mark.parametrize('setting, offered', [
    (None, INSTALLED),
    (' hu,PL, en,hu,,', ['hu', 'pl', 'en']),  # order kept; case, spaces, duplicates
    ('he,pl', ['pl']),                         # he has no file
    ('he,xx', INSTALLED),                      # none have files: everything
])
def test_offered(setting, offered):
    assert A._offered_langs(setting, INSTALLED) == offered


@pytest.mark.parametrize('setting, default', [('pl', 'pl'), (None, 'hu'), ('he', 'hu'), ('de', 'hu')])
def test_default_is_always_offered(setting, default):
    assert A._default_lang(setting, ['hu', 'pl']) == default


@pytest.mark.parametrize('session_lang', ['de', 'he', None])  # not offered / no file / unset
def test_session_language_not_offered_uses_default(monkeypatch, session_lang):
    monkeypatch.setattr(A, 'SUPPORTED_LANGS', ['hu', 'pl'])
    monkeypatch.setattr(A, 'DEFAULT_LANG', 'pl')
    with A.app.test_request_context():
        A.session['lang'] = session_lang
        assert A._lang() == 'pl'


def test_profile_language_without_file_is_kept(monkeypatch):
    """A child profile stored with 'he' (no file here; the agent may know it):
    the select still shows it, and saving it doesn't reset it."""
    monkeypatch.setattr(A, 'SUPPORTED_LANGS', ['en', 'pl'])
    src = open(os.path.join(A.app.root_path, 'templates', 'profile.html')).read()
    start = src.index('{% set lang_options')
    select = src[start:src.index('{% endfor %}', start) + len('{% endfor %}')]
    with A.app.test_request_context():
        html = A.app.jinja_env.from_string(select).render(
            profile={'language': 'he'}, SUPPORTED_LANGS=A.SUPPORTED_LANGS)
    assert 'value="he"\n            selected' in html

    c = A.app.test_client()
    with c.session_transaction() as s:
        s['token'] = 't'
    calls = []
    monkeypatch.setattr(A, 'api', lambda *args, **kwargs: calls.append((args, kwargs)))
    c.post('/profiles/p1/language', data={'language': 'he'})
    assert calls == []
    c.post('/profiles/p1/language', data={'language': 'pl'})
    assert calls == [(('PATCH', '/profiles/p1'), {'json': {'language': 'pl'}})]
