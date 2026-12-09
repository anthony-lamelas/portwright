"""Gates: pass/fail checks run by plain code. Agents can't decide their own result."""

from __future__ import annotations

from dataclasses import dataclass, field


@dataclass
class GateResult:
    """The outcome of one gate. ``summary`` is short enough to show an agent."""

    name: str
    passed: bool
    summary: str
    details: dict = field(default_factory=dict)

    def to_dict(self) -> dict:
        # Not dataclasses.asdict: it recurses about two frames a level, and a check's
        # values can nest deep enough to pass JSON yet overflow it (#262). details is
        # already JSON data; a shallow copy keeps the record apart from this result.
        return {"name": self.name, "passed": self.passed, "summary": self.summary, "details": dict(self.details)}
