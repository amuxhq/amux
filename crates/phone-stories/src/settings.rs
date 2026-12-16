//! Settings (signed in, signed out, paywall, delete account, large text)
//! and reporting a problem (ready, sent).

use app_core::accounts::{AccountsAct, LeavingQuestion};
use app_core::kit::{FileBytes, HostNews, Input, StoreNews, StorePlan};
use app_core::reports::{Area, FrameSize, Frozen, Picture, ReportStanding, ReportView, ReportsAct};
use app_core::{Act, FieldId, Offer};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage};
use app_world::World;

use crate::pocket::{ADA, MAC, PHONE, PICTURE, Pocket, Screens};

pub fn write(screens: &Screens) {
    signed_in_and_delete(screens);
    signed_out(screens);
    paywall(screens);
    report(screens);
}

fn signed_in_and_delete(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.at_account(ADA, |a| {
        a.name = Some("Ada Lovelace".to_owned());
        a.pays = true;
    });
    w.pair(phone, mac);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    p.go(PhoneIntent::Open(PhonePage::Settings));
    let account = p.app.screen().pages.account.as_ref().expect("account");
    assert_eq!(account.account.email, ADA);
    p.write(screens, "settings.signed-in");
    p.write(screens, "settings.large-text");

    // settings.delete: ask to delete account, with email typed to confirm
    let profile = p.profile();
    p.go(Act::Accounts(AccountsAct::Delete(profile)));
    p.app.write_over(&FieldId::AccountEmail, ADA);
    p.w.settle();
    let question = p
        .app
        .screen()
        .pages
        .accounts
        .as_ref()
        .and_then(|a| a.question.as_ref())
        .expect("delete question is shown");
    let LeavingQuestion::Delete { delete, .. } = question else {
        panic!("expected Delete question, got {question:?}");
    };
    assert!(matches!(delete, Offer::Ready(_)));
    p.write(screens, "settings.delete");
}

fn signed_out(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    w.pair(phone, mac);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    p.go(PhoneIntent::Open(PhonePage::Settings));
    let account = p.app.screen().pages.account.as_ref().expect("account");
    assert!(account.account.email.is_empty());
    p.write(screens, "settings.signed-out");
}

fn paywall(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.pair(phone, mac);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    let profile = p.profile();
    p.go(Act::Accounts(AccountsAct::GetPro(profile)));
    p.host(HostNews::Store(StoreNews::Plans(vec![
        StorePlan {
            product: "amux_pro_yearly".to_owned(),
            yearly: true,
            price: "$80/year".to_owned(),
            saving: Some("Save 33%".to_owned()),
        },
        StorePlan {
            product: "amux_pro_monthly".to_owned(),
            yearly: false,
            price: "$10/month".to_owned(),
            saving: None,
        },
    ])));
    let pro = p.app.screen().pages.pro.as_ref().expect("Pro page is open");
    assert_eq!(pro.plans.as_ref().map(Vec::len), Some(2));
    p.write(screens, "settings.paywall");
}

fn report(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.pair(phone, mac);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    let frozen = Frozen {
        size: FrameSize::Points {
            width: 393.0,
            height: 852.0,
            scale: 3,
        },
        pictures: vec![Picture {
            name: "frame.png".to_owned(),
            source: 1,
        }],
        detail: None,
        build: "0.11.0".to_owned(),
        git_sha: "abcdef0".to_owned(),
    };
    p.go(Act::Reports(ReportsAct::Begin(frozen)));
    let Some(ReportView::Open(open)) = p.app.screen().pages.report.clone() else {
        panic!("report is open");
    };
    assert_eq!(open.standing, ReportStanding::Writing);
    p.write(screens, "report.ready");

    // report.sent: note + mark + send
    p.app.write_over(
        &FieldId::ReportNote,
        "Scroll jumped past the last prompt after reconnect.",
    );
    p.w.settle();
    p.go(Act::Reports(ReportsAct::Mark(Area {
        x: 47.0,
        y: 204.0,
        width: 299.0,
        height: 170.0,
    })));
    let mark_id = match p.app.screen().pages.report.as_ref() {
        Some(ReportView::Open(open)) => open.marks[0].id,
        other => panic!("report open: {other:?}"),
    };
    p.app
        .write_over(&FieldId::ReportMark(mark_id), "Jump happened here");
    p.w.settle();
    let send = match p.app.screen().pages.report.as_ref() {
        Some(ReportView::Open(open)) => open.send.clone(),
        other => panic!("report open: {other:?}"),
    };
    p.press(&send);
    p.app.step(Input::FileRead {
        source: 1,
        read: Ok(FileBytes::of(PICTURE.to_vec())),
    });
    p.w.settle();
    let Some(ReportView::Open(open)) = p.app.screen().pages.report.clone() else {
        panic!("report stays open when sent");
    };
    assert!(matches!(open.standing, ReportStanding::Sent { .. }));
    p.write(screens, "report.sent");
}
