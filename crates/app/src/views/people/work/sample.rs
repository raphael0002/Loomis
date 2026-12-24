//! What the server would answer about the sample workspace's people, which has none.
use client::now_ms;
use domain::{
    Day, FinishedWork, MembershipStatus, PlannedDay, StatusCategory, UserId, UsualDay, UsualRange,
};
use protocol::{
    AuditEntry, AuditKind, AuditPage, PeopleReport, PersonReport, PersonWork, UsualRanges,
    WorkEvent, WorkEventKind, WorkedTask,
};
use uuid::Uuid;

use super::super::{
    super::{
        Workspace,
        planning::{today, weekday},
    },
    ask::Got,
};

const HOUR_MS: i64 = 60 * 60 * 1000;

/// One person's numbers, for four weeks.
struct Told {
    /// Hours in each of the last eight weeks.
    weeks: [u32; 8],
    week_hours: u16,
    /// Finished, with a due date, on time, in as many weeks before, reopened.
    done: [u32; 5],
    /// Hours from started to done.
    finish: u32,
    doing: u32,
    /// Hours planned on each working day of the next two weeks; `None` for a day off.
    plan: [Option<u32>; 10],
}

const TOLD: [Told; 3] = [
    Told {
        weeks: [38, 41, 36, 40, 42, 44, 39, 43],
        week_hours: 40,
        done: [22, 20, 18, 17, 2],
        finish: 50,
        doing: 3,
        plan: [
            Some(7),
            Some(8),
            Some(10),
            Some(9),
            Some(6),
            Some(5),
            Some(8),
            Some(4),
            Some(3),
            None,
        ],
    },
    Told {
        weeks: [30, 28, 31, 29, 27, 30, 32, 29],
        week_hours: 30,
        done: [14, 12, 10, 15, 1],
        finish: 62,
        doing: 2,
        plan: [
            Some(4),
            Some(5),
            Some(6),
            Some(6),
            Some(3),
            Some(2),
            Some(4),
            Some(5),
            Some(0),
            None,
        ],
    },
    Told {
        weeks: [34, 37, 40, 33, 36, 38, 35, 31],
        week_hours: 40,
        done: [18, 15, 13, 16, 3],
        finish: 38,
        doing: 4,
        plan: [
            Some(6),
            Some(7),
            Some(5),
            Some(8),
            Some(8),
            None,
            Some(6),
            Some(3),
            Some(2),
            Some(1),
        ],
    },
];

const USUAL: UsualRanges = UsualRanges {
    hours: Some(UsualRange { low: 87, high: 104 }),
    finished: Some(UsualRange { low: 13, high: 21 }),
    on_time: Some(UsualRange { low: 80, high: 92 }),
    to_finish: Some(UsualRange { low: 36, high: 72 }),
    reopened: Some(UsualRange { low: 3, high: 11 }),
    doing: Some(UsualRange { low: 2, high: 4 }),
};

/// Minutes logged at each hour from 8 to 19, on a full day.
const HOURS: [u16; 11] = [10, 45, 58, 60, 40, 20, 52, 60, 55, 35, 8];

impl Told {
    fn work(&self, user: UserId, weeks: u16, today: Day) -> PersonWork {
        let skip = self.weeks.len().saturating_sub(weeks.into());
        let times = u32::from(weeks) / 4;
        let [finished, dated, on_time, before, reopened] = self.done.map(|n| n * times);
        let days = (1..=14).map(|ahead| today.plus(ahead));
        let days = days.filter(|day| weekday(*day) < 5);
        PersonWork {
            user,
            weeks: self
                .weeks
                .iter()
                .skip(skip)
                .map(|hours| hours * 60)
                .collect(),
            week_minutes: self.week_hours * 60,
            day_minutes: u32::from(self.week_hours) * 12,
            done: FinishedWork {
                finished,
                dated,
                on_time,
                hours: Some(self.finish),
            },
            finished_before: before,
            reopened,
            reopened_of: finished,
            doing: self.doing,
            plan: days
                .zip(self.plan)
                .map(|(day, hours)| PlannedDay {
                    day,
                    minutes: hours.map(|hours| hours * 60),
                })
                .collect(),
            unplanned: 1,
        }
    }
}

impl Workspace {
    /// Puts the sample's answers where the server's go.
    pub(super) fn fill_work(&mut self) {
        let Some(work) = &self.work else {
            return;
        };
        let (weeks, person) = (work.weeks, work.person);
        let team = work.team.here().is_none().then(|| self.sample_team(weeks));
        let one = person.filter(|_| work.one.here().is_none());
        let one = one.map(|user| self.sample_person(user, weeks));
        let views = person.map_or_else(
            || "Opened People".to_owned(),
            |user| format!("Opened {}'s page", super::Named::of(self, user).name),
        );
        let seen = self.sample_people();
        if let Some(work) = &mut self.work {
            if let Some(team) = team {
                work.team.got = Got::Here(team);
            }
            if let Some(one) = one {
                work.one.got = Got::Here(one);
            }
            let entries = seen
                .iter()
                .filter(|user| Some(**user) != person)
                .take(2)
                .zip([3, 26])
                .map(|(user, ago)| AuditEntry {
                    id: Uuid::from_u128(ago),
                    at_ms: now_ms() - i64::try_from(ago).unwrap_or(0) * HOUR_MS,
                    actor: Some(*user),
                    kind: AuditKind::Private,
                    what: views.clone(),
                    device: String::new(),
                });
            work.views.got = Got::Here(AuditPage {
                entries: entries.collect(),
                more: false,
            });
        }
    }

    fn sample_people(&self) -> Vec<UserId> {
        let model = self.engine.model();
        let mut people: Vec<_> = model
            .members()
            .filter(|who| who.status == MembershipStatus::Active && !model.held(who).kind.guest())
            .map(|who| (who.name.clone(), who.user))
            .collect();
        people.sort();
        people.into_iter().map(|(_, user)| user).collect()
    }

    fn sample_team(&self, weeks: u16) -> PeopleReport {
        let today = today();
        let people = self.sample_people().into_iter().zip(&TOLD);
        PeopleReport {
            today,
            people: people
                .map(|(user, told)| told.work(user, weeks, today))
                .collect(),
            quiet: Vec::new(),
            usual: USUAL,
        }
    }

    fn sample_person(&self, user: UserId, weeks: u16) -> PersonReport {
        let today = today();
        let at = self.sample_people().iter().position(|who| *who == user);
        let told = &TOLD[at.unwrap_or(0) % TOLD.len()];
        let work = told.work(user, weeks, today);
        let total = work.minutes();
        let model = self.engine.model();
        let mut projects: Vec<_> = model.projects().map(|project| Some(project.id)).collect();
        projects.truncate(3);
        projects.push(None);
        let shares = [55, 25, 12];
        let mut left = total;
        let count = projects.len();
        let projects = projects.into_iter().enumerate().map(|(at, project)| {
            let share = shares.get(at).filter(|_| at + 1 < count);
            let minutes = share.map_or(left, |share| total * share / 100);
            left -= minutes;
            (project, minutes)
        });
        let projects = projects.collect();
        let mut clock = [[0; 24]; 7];
        for (day, hours) in clock.iter_mut().take(5).enumerate() {
            for (minutes, full) in hours.iter_mut().skip(8).zip(HOURS) {
                *minutes = minutes_of(full, day);
            }
        }
        let mine: Vec<_> = model
            .issues()
            .filter(|issue| issue.assignee == Some(user))
            .collect();
        let done: Vec<_> = model
            .states()
            .filter(|state| state.category == StatusCategory::Done)
            .map(|state| state.id)
            .collect();
        let tasks = mine.iter().zip(1..).map(|(issue, at)| WorkedTask {
            issue: issue.id,
            project: issue.project,
            number: issue.number,
            title: issue.title.clone(),
            state: issue.state,
            minutes: 95 * at,
            completed: done.contains(&issue.state).then(|| today.plus(-2)),
            due: issue.due,
        });
        let kinds = [
            (WorkEventKind::Logged, Some(135)),
            (WorkEventKind::Review, None),
            (WorkEventKind::Logged, Some(90)),
            (WorkEventKind::Finished, None),
            (WorkEventKind::Started, None),
            (WorkEventKind::Reopened, None),
            (WorkEventKind::Created, None),
        ];
        let log = mine.iter().cycle().zip(kinds).zip(0..);
        let log = log.map(|((issue, (kind, minutes)), at)| WorkEvent {
            at_ms: now_ms() - (1 + at * 7) * HOUR_MS,
            kind,
            issue: issue.id,
            project: issue.project,
            title: issue.title.clone(),
            minutes,
            state: None,
        });
        PersonReport {
            today,
            usual: USUAL,
            trend: told.weeks.iter().map(|hours| hours * 60).collect(),
            projects,
            clock,
            day: Some(UsualDay {
                starts: 8 * 60 + 50,
                ends: 17 * 60 + 55,
                varies: 25,
            }),
            weekend: 0,
            tasks: tasks.collect(),
            more_tasks: 0,
            log: log.collect(),
            more_log: false,
            work,
        }
    }
}

/// Fridays end early.
const fn minutes_of(full: u16, day: usize) -> u16 {
    if day == 4 { full / 2 } else { full }
}
