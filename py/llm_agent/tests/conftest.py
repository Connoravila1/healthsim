import json
import pathlib

import pytest

FIXTURES = pathlib.Path(__file__).parent / "fixtures"


def load_requests() -> dict[str, dict]:
    return {p.stem: json.loads(p.read_text()) for p in sorted((FIXTURES / "requests").glob("*.json"))}


@pytest.fixture(scope="session")
def requests_json() -> dict[str, dict]:
    return load_requests()
