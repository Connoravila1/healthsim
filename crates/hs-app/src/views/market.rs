//! Market: emergent actor types, enterprise entry and exit, prices, counts, consolidation.

use super::{empty_state, set_label};
use crate::analysis::{capability_label, emergence, enterprise_flows, format_value, market_kind_label, metric_info, Fmt, ResultSet};
use crate::app::App;
use crate::plots::{plot_bands, series_plot, stacked_years, Band, Decor};
use crate::style::{self, pal, scenario_color};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use hs_core::care::ServiceLine;
use hs_core::enterprise::CapabilityKind;
use hs_core::metrics::MarketEventKind;
use std::collections::BTreeSet;

/// View state of the market page.
#[derive(Default)]
pub struct MarketState {
    set: Option<u64>,
    run: usize,
    line: usize,
    kind: Option<MarketEventKind>,
}

impl App {
    /// The market page.
    pub fn market_page(&mut self, ui: &mut egui::Ui) {
        style::page_title(ui, "Market", "Which products and kinds of firm emerged, when, and what happened to prices and the number of firms.");
        let App { sets, selected, market, .. } = self;
        let sel: Vec<&ResultSet> = sets.iter().filter(|s| selected.contains(&s.id)).collect();
        if sel.is_empty() {
            empty_state(ui, "Market needs result sets with market history.");
            return;
        }
        let p = pal();
        if market.set.is_none_or(|t| !sel.iter().any(|s| s.id == t)) {
            market.set = Some(sel[0].id);
        }
        let set = *sel.iter().find(|s| Some(s.id) == market.set).unwrap_or(&sel[0]);
        market.run = market.run.min(set.runs.len().saturating_sub(1));
        egui::ScrollArea::vertical().id_salt("market-scroll").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Detail for");
                egui::ComboBox::from_id_salt("mk-set").selected_text(set.name.clone()).show_ui(ui, |ui| {
                    for s in &sel {
                        if style::option(ui, Some(s.id) == market.set, &s.name).clicked() {
                            market.set = Some(s.id);
                        }
                    }
                });
                ui.label("run");
                ui.add(egui::DragValue::new(&mut market.run).range(0..=set.runs.len().saturating_sub(1)));
                style::caption(ui, "Event lists and the founding chart show one run; tables and paths summarise all runs.");
            });
            ui.add_space(8.0);

            // Emergent actor types.
            style::section_label(ui, "Emergent actor types");
            let em: Vec<_> = sel.iter().map(|s| emergence(s)).collect();
            let caps: BTreeSet<CapabilityKind> = em.iter().flat_map(|m| m.keys().copied()).collect();
            style::card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if caps.is_empty() {
                    style::caption(ui, "No new actor types appeared in these runs.");
                    return;
                }
                style::caption(ui, "Share of runs in which the capability first appeared, and the median year of first appearance (measured years).");
                style::hscroll(ui, "market-table-1-x", 240.0 + 150.0 * sel.len() as f32, |ui| {
                let mut tb = TableBuilder::new(ui).id_salt("market-table-1").striped(true).column(Column::auto().at_least(240.0));
                for _ in &sel {
                    tb = tb.column(Column::remainder().at_least(150.0));
                }
                tb.header(24.0, |mut h| {
                    h.col(|ui| {
                        ui.label(RichText::new("Capability").color(p.muted));
                    });
                    for s in &sel {
                        h.col(|ui| set_label(ui, s));
                    }
                })
                .body(|body| {
                    let caps: Vec<CapabilityKind> = caps.iter().copied().collect();
                    body.rows(24.0, caps.len(), |mut row| {
                        let c = caps[row.index()];
                        row.col(|ui| {
                            ui.label(capability_label(c));
                        });
                        for (i, s) in sel.iter().enumerate() {
                            row.col(|ui| match em[i].get(&c) {
                                Some(e) => {
                                    ui.label(format!("{:.0}% of runs, from {}", e.share_of_runs * 100.0, s.date(e.median_month.round() as i64)));
                                }
                                None => {
                                    ui.label(RichText::new("did not emerge").color(p.faint));
                                }
                            });
                        }
                    });
                });
                });
            });
            if let Some(run) = set.runs.get(market.run) {
                egui::CollapsingHeader::new(format!("First appearances in {} run {}", set.name, run.run_index)).id_salt("mk-first").show(ui, |ui| {
                    for a in &run.market_history.first_appearances {
                        ui.label(format!("{}: {}", set.date(a.month.0 as i64), a.description));
                    }
                    if run.market_history.first_appearances.is_empty() {
                        style::caption(ui, "None in this run.");
                    }
                });
            }
            ui.add_space(12.0);

            // Founding and exit.
            style::section_label(ui, "Enterprise founding and exit");
            if let Some(run) = set.runs.get(market.run) {
                let flows = enterprise_flows(run, set.warmup_months());
                if flows.is_empty() {
                    style::caption(ui, "No founding or exit events in this run.");
                } else {
                    let lo = *flows.keys().next().unwrap_or(&0);
                    let hi = *flows.keys().next_back().unwrap_or(&0);
                    let years: Vec<i32> = (lo.max(0)..=hi).collect();
                    let founded: Vec<f64> = years.iter().map(|y| flows.get(y).map(|f| f.0 as f64).unwrap_or(0.0)).collect();
                    let exited: Vec<f64> = years.iter().map(|y| -(flows.get(y).map(|f| f.1 as f64).unwrap_or(0.0))).collect();
                    style::card(ui, |ui| {
                        ui.label(RichText::new(format!("{}, run {}: entries up, exits down", set.name, run.run_index)).size(16.0));
                        stacked_years(ui, "mk-flows", &[("Founded or entered".to_string(), crate::style::scenario_color(2), founded), ("Exited".to_string(), crate::style::scenario_color(4), exited)], Fmt::Count, 220.0, true, set.meta.start_year);
                        if lo < 0 {
                            style::caption(ui, "Warm-up years are not shown.");
                        }
                    });
                }
            }
            ui.add_space(12.0);

            // Prices.
            style::section_label(ui, "Price index by service line");
            ui.horizontal_wrapped(|ui| {
                ui.label("Service line");
                egui::ComboBox::from_id_salt("mk-line").selected_text(ServiceLine::ALL[market.line.min(ServiceLine::COUNT - 1)].label()).show_ui(ui, |ui| {
                    for (i, l) in ServiceLine::ALL.iter().enumerate() {
                        style::option_value(ui, &mut market.line, i, l.label());
                    }
                });
            });
            let key = format!("price_index.{}", ServiceLine::ALL[market.line.min(ServiceLine::COUNT - 1)].slug());
            style::card(ui, |ui| {
                series_plot(ui, "mk-price", &sel, &key, 260.0, true, true, true);
            });
            ui.add_space(6.0);
            egui::CollapsingHeader::new("Final-year price index, every service line").id_salt("mk-price-table").show(ui, |ui| {
                style::hscroll(ui, "market-table-2-x", 200.0 + 110.0 * sel.len() as f32, |ui| {
                let mut tb = TableBuilder::new(ui).id_salt("market-table-2").striped(true).column(Column::auto().at_least(200.0));
                for _ in &sel {
                    tb = tb.column(Column::remainder().at_least(110.0));
                }
                tb.header(22.0, |mut h| {
                    h.col(|ui| {
                        ui.label("Service line");
                    });
                    for s in &sel {
                        h.col(|ui| set_label(ui, s));
                    }
                })
                .body(|body| {
                    body.rows(22.0, ServiceLine::COUNT, |mut row| {
                        let l = ServiceLine::ALL[row.index()];
                        let k = format!("price_index.{}", l.slug());
                        row.col(|ui| {
                            ui.label(l.label());
                        });
                        for s in &sel {
                            row.col(|ui| {
                                ui.label(s.series(&k).and_then(|v| v.last()).map(|x| format_value(Fmt::Index, x.mean)).unwrap_or_default());
                            });
                        }
                    });
                });
                });
            });
            ui.add_space(12.0);

            // Counts.
            style::section_label(ui, "Providers, firms and products");
            let nc = style::card_columns(ui, 3);
            for chunk in ["provider_count", "firm_count", "product_count"].chunks(nc) {
                ui.columns(nc, |cols| {
                    for (i, k) in chunk.iter().enumerate() {
                        let ui = &mut cols[i];
                        style::card(ui, |ui| {
                            ui.label(RichText::new(metric_info(k).label).size(15.0));
                            series_plot(ui, &format!("mk-count-{k}"), &sel, k, 200.0, false, true, true);
                        });
                    }
                });
            }
            ui.add_space(12.0);

            // Consolidation proxy.
            style::section_label(ui, "Consolidation (proxy)");
            style::caption(ui, "The result schema carries no concentration index, so this view shows providers relative to the first measured year (below 1 means fewer providers) and counts of provider and firm exits.");
            let bands: Vec<Band> = sel
                .iter()
                .filter_map(|s| {
                    let v = s.series("provider_count")?;
                    let base = v.first()?.mean.max(1.0);
                    Some(Band { name: s.name.clone(), color: scenario_color(s.color), mean: v.iter().map(|x| x.mean / base).collect(), p5: v.iter().map(|x| x.p5 / base).collect(), p95: v.iter().map(|x| x.p95 / base).collect() })
                })
                .collect();
            style::card(ui, |ui| {
                plot_bands(ui, "mk-consol", &bands, Fmt::Index, &Decor::from_sets(&sel, true, true), 220.0, false);
                for s in &sel {
                    let exits: f64 = s.runs.iter().map(|r| r.market_history.events.iter().filter(|e| matches!(e.kind, MarketEventKind::ProviderExited | MarketEventKind::FirmExited)).count() as f64).sum::<f64>() / s.runs.len().max(1) as f64;
                    ui.horizontal_wrapped(|ui| {
                        set_label(ui, s);
                        style::caption(ui, format!("{exits:.1} provider or firm exits per run"));
                    });
                }
            });
            ui.add_space(12.0);

            // Event log.
            style::section_label(ui, "Event log");
            ui.horizontal_wrapped(|ui| {
                ui.label("Show");
                let kinds = [None, Some(MarketEventKind::CapabilityFirstAppearance), Some(MarketEventKind::EnterpriseFounded), Some(MarketEventKind::EnterpriseExited), Some(MarketEventKind::ProductLaunched), Some(MarketEventKind::ProviderExited), Some(MarketEventKind::ProviderEntered), Some(MarketEventKind::Negotiation)];
                egui::ComboBox::from_id_salt("mk-kind").selected_text(market.kind.map(market_kind_label).unwrap_or("all events")).show_ui(ui, |ui| {
                    for k in kinds {
                        style::option_value(ui, &mut market.kind, k, k.map(market_kind_label).unwrap_or("all events"));
                    }
                });
            });
            if let Some(run) = set.runs.get(market.run) {
                                let events: Vec<_> = run.market_history.events.iter().filter(|e| market.kind.is_none_or(|k| k == e.kind)).collect();
                style::hscroll(ui, "market-table-3-x", 520.0, |ui| {
                TableBuilder::new(ui).id_salt("market-table-3")
                    .striped(true)
                    .column(Column::exact(70.0))
                    .column(Column::auto().at_least(150.0))
                    .column(Column::remainder())
                    .min_scrolled_height(100.0)
                    .max_scroll_height(320.0)
                    .header(22.0, |mut h| {
                        for t in ["Year", "Event", "Description"] {
                            h.col(|ui| {
                                ui.label(RichText::new(t).color(p.muted));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(22.0, events.len(), |mut row| {
                            let e = events[row.index()];
                            row.col(|ui| {
                                ui.label(set.date(e.month.0 as i64));
                            });
                            row.col(|ui| {
                                ui.label(market_kind_label(e.kind));
                            });
                            row.col(|ui| {
                                ui.label(&e.description);
                            });
                        });
                    });
                });
            }
            ui.add_space(20.0);
        });
    }
}
