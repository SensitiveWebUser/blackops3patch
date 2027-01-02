// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::mods_answers::Answer;

pub const SESSION_CAP: usize = 1024;

#[derive(Debug, Default)]
pub struct SessionAnswers {
    entries: Vec<SessionEntry>,
}

#[derive(Debug)]
struct SessionEntry {
    key: Vec<u8>,
    answer: Answer,
    asked: bool,
}

impl SessionAnswers {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn get(&self, key: &[u8]) -> Option<Answer> {
        self.entries
            .iter()
            .find(|e| e.key.as_slice() == key)
            .map(|e| e.answer)
    }

    pub fn set(&mut self, key: &[u8], answer: Answer, only_if_absent: bool) {
        self.put(key, answer, true, only_if_absent);
    }

    pub fn set_not_asked(&mut self, key: &[u8]) {
        self.put(key, Answer::Deny, false, true);
    }

    /// When full, the oldest entry that was not asked goes first. Only an answer replaces an answer.
    fn put(&mut self, key: &[u8], answer: Answer, asked: bool, only_if_absent: bool) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.key.as_slice() == key) {
            if !(only_if_absent && e.asked) {
                e.answer = answer;
                e.asked = asked;
            }
            return;
        }
        if self.entries.len() >= SESSION_CAP {
            let not_asked = self.entries.iter().position(|e| !e.asked);
            if not_asked.is_none() && !asked {
                return;
            }
            self.entries.remove(not_asked.unwrap_or(0));
        }
        self.entries.push(SessionEntry {
            key: key.to_vec(),
            answer,
            asked,
        });
    }

    pub fn remove(&mut self, key: &[u8]) {
        self.entries.retain(|e| e.key.as_slice() != key);
    }

    pub fn clear_not_asked(&mut self) {
        self.entries.retain(|e| e.asked);
    }
}
