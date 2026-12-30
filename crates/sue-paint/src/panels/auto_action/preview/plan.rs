//! Only these commands have a pure plan. A recording may contain many
//! more, but the preview never calls the general command dispatcher.

use crate::filters::Filter;
use crate::panels::auto_action::{AutoAction, Step};
use crate::panels::auto_settings;
use crate::select::Selection;

#[derive(Clone, Copy)]
pub(super) struct Parameter {
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub initial: f32,
    pub integer: bool,
}

const fn number(label: &'static str, min: f32, max: f32, initial: f32) -> Parameter {
    Parameter {
        label,
        min,
        max,
        initial,
        integer: false,
    }
}

const fn whole(label: &'static str, min: f32, max: f32, initial: f32) -> Parameter {
    Parameter {
        integer: true,
        ..number(label, min, max, initial)
    }
}

impl Parameter {
    fn accepts(self, value: f32) -> bool {
        (self.min..=self.max).contains(&value) && (!self.integer || value.fract() == 0.0)
    }
}

pub(super) struct Schema {
    pub command: &'static str,
    prefix: &'static str,
    pub fields: &'static [Parameter],
    filter: fn([f32; 3]) -> Option<Filter>,
}

// These ranges and defaults match the native filter dialogs. The fixed
// prefix distinguishes settings of a different command in a shared set.
pub(super) const SCHEMAS: &[Schema] = &[
    Schema {
        command: "filter.brightness",
        prefix: "brightness:",
        fields: &[
            number("brightness", -1.0, 1.0, 0.0),
            number("contrast", -1.0, 1.0, 0.0),
        ],
        filter: |[brightness, contrast, _]| {
            Some(Filter::BrightnessContrast {
                brightness,
                contrast,
            })
        },
    },
    Schema {
        command: "filter.hue",
        prefix: "hue:",
        fields: &[
            number("hue", -180.0, 180.0, 0.0),
            number("saturation", -1.0, 1.0, 0.0),
            number("luminosity", -1.0, 1.0, 0.0),
        ],
        filter: |[hue, saturation, luminosity]| {
            Some(Filter::HueSaturation {
                hue,
                saturation,
                luminosity,
            })
        },
    },
    Schema {
        command: "filter.gaussian",
        prefix: "gaussian=",
        fields: &[number("radius", 0.5, 100.0, 4.0)],
        filter: |[radius, ..]| Some(Filter::GaussianBlur { radius }),
    },
    Schema {
        command: "filter.posterize",
        prefix: "posterize:",
        fields: &[whole("filter-levels", 2.0, 32.0, 4.0)],
        filter: |[levels, ..]| {
            Some(Filter::Posterize {
                levels: levels as u32,
            })
        },
    },
    Schema {
        command: "filter.binarize",
        prefix: "binarize:",
        fields: &[number("threshold", 0.0, 1.0, 0.5)],
        filter: |[threshold, ..]| Some(Filter::Binarize { threshold }),
    },
    Schema {
        command: "filter.mosaic",
        prefix: "mosaic=",
        fields: &[whole("block-size", 2.0, 200.0, 12.0)],
        filter: |[size, ..]| Some(Filter::Mosaic { size: size as u32 }),
    },
    Schema {
        command: "filter.invert",
        prefix: "",
        fields: &[],
        filter: |_| Some(Filter::Invert),
    },
    Schema {
        command: "filter.grayscale",
        prefix: "",
        fields: &[],
        filter: |_| {
            Some(Filter::GradientMap {
                from: [0; 3],
                to: [255; 3],
            })
        },
    },
    Schema {
        command: "filter.sharpen",
        prefix: "",
        fields: &[],
        filter: |_| Some(Filter::Sharpen { amount: 0.8 }),
    },
    Schema {
        command: "filter.sharpen_strong",
        prefix: "",
        fields: &[],
        filter: |_| Some(Filter::Sharpen { amount: 2.0 }),
    },
    Schema {
        command: "filter.blur",
        prefix: "",
        fields: &[],
        filter: |_| Some(Filter::GaussianBlur { radius: 1.0 }),
    },
    Schema {
        command: "filter.blur_strong",
        prefix: "",
        fields: &[],
        filter: |_| Some(Filter::GaussianBlur { radius: 3.0 }),
    },
    Schema {
        command: "layer.duplicate",
        prefix: "",
        fields: &[],
        filter: |_| None,
    },
];

pub(super) fn label(command: &str) -> String {
    crate::commands::registry()
        .label(command)
        .unwrap_or_else(|| command.chars().take(72).collect())
}

#[derive(Clone, Debug)]
pub(super) struct Row {
    pub title: String,
    pub checked: bool,
    pub dialog: bool,
    pub index: Option<usize>,
    pub values: [f32; 3],
    pub problem: Option<String>,
}

impl Row {
    pub fn new(command: &str, settings: Option<&str>, checked: bool, dialog: bool) -> Self {
        let mut row = Self {
            title: label(command),
            checked,
            dialog,
            index: SCHEMAS.iter().position(|spec| spec.command == command),
            values: [0.0; 3],
            problem: None,
        };
        if let Some(index) = row.index {
            if row.read(&SCHEMAS[index], settings).is_none() {
                row.problem = Some(tr!("auto-preview-bad"));
            }
        } else {
            row.problem = Some(tr!("auto-preview-unknown"));
        }
        row
    }

    fn read(&mut self, spec: &Schema, settings: Option<&str>) -> Option<()> {
        let mut entries = match settings {
            Some(text) if !spec.fields.is_empty() && text.len() <= 256 => Some(
                text.strip_prefix("filter:")?
                    .strip_prefix(spec.prefix)?
                    .split(','),
            ),
            Some(_) => return None,
            None => None,
        };
        for (field, value) in spec.fields.iter().zip(&mut self.values) {
            *value = match entries.as_mut() {
                Some(parts) => parts.next()?.trim().parse().ok()?,
                None => field.initial,
            };
            if !field.accepts(*value) {
                return None;
            }
        }
        entries
            .and_then(|mut parts| parts.next())
            .is_none()
            .then_some(())
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Plan {
    pub duplicate: bool,
    filters: Vec<Filter>,
}

impl Plan {
    pub fn has_filters(&self) -> bool {
        !self.filters.is_empty()
    }

    /// Compile every checked step, or refuse the entire request before
    /// producing any pixels. A disabled unsupported step is left alone.
    pub fn compile(rows: &[Row]) -> Result<Self, String> {
        let mut out = Self::default();
        for (number, row) in rows.iter().enumerate().filter(|(_, row)| row.checked) {
            let error = || tr!("auto-preview-invalid", number = number + 1);
            let spec = &SCHEMAS[row.index.ok_or_else(error)?];
            if row.problem.is_some()
                || !crate::commands::registry()
                    .flags(spec.command)
                    .has(sue_wm::Flags::RECORDABLE)
                || !spec
                    .fields
                    .iter()
                    .zip(row.values)
                    .all(|(field, value)| field.accepts(value))
            {
                return Err(error());
            }
            if let Some(filter) = (spec.filter)(row.values) {
                out.filters.push(filter);
            } else if out.duplicate || !out.filters.is_empty() {
                return Err(tr!("auto-preview-order"));
            } else {
                out.duplicate = true;
            }
        }
        if !out.duplicate && out.filters.is_empty() {
            return Err(tr!("auto-preview-none"));
        }
        Ok(out)
    }

    pub fn apply<S: sue_core::Depth>(
        &self,
        pixels: &mut [S],
        [w, h]: [u32; 2],
        selection: Option<&Selection>,
        offset: [i64; 2],
        scale: f32,
    ) {
        for &filter in &self.filters {
            let scaled = match filter {
                Filter::GaussianBlur { radius } => Filter::GaussianBlur {
                    radius: radius * scale,
                },
                Filter::Mosaic { size } => Filter::Mosaic {
                    size: (size as f32 * scale).round().max(1.0) as u32,
                },
                other => other,
            };
            scaled.apply(pixels, w, h, selection, offset);
        }
    }
}

/// The filters `steps` lay over a flat picture, in order, when that is all
/// they do. A copy made first is passed over: the picture's own file stays
/// as it was. `None` for an action that needs a canvas, or that would ask.
pub(in crate::panels::auto_action) fn over_a_picture(steps: &[Step]) -> Option<Vec<Filter>> {
    let steps = match steps {
        [first, rest @ ..] if first.command == "layer.duplicate" => rest,
        steps => steps,
    };
    let filters: Option<Vec<Filter>> = steps
        .iter()
        .map(|step| {
            let spec = SCHEMAS.iter().find(|spec| spec.command == step.command);
            match &step.settings {
                _ if step.dialog => None,
                // A step's own settings may be of any filter dialog.
                Some(text) => auto_settings::filter_of(text.strip_prefix("filter:")?),
                None => {
                    let spec = spec?;
                    let mut values = [0.0; 3];
                    for (value, field) in values.iter_mut().zip(spec.fields) {
                        *value = field.initial;
                    }
                    (spec.filter)(values)
                }
            }
        })
        .collect();
    filters.filter(|filters| !filters.is_empty())
}

/// Save only the reviewed commands. Their native settings are understood
/// by Play, keyboard shortcuts and shared .sueactions files.
pub(super) fn action_copy(rows: &[Row], name: &str) -> Result<AutoAction, String> {
    Plan::compile(rows)?;
    let mut action = AutoAction::new(name, &[]);
    for row in rows.iter().filter(|row| row.checked) {
        let spec = &SCHEMAS[row.index.ok_or_else(|| tr!("auto-preview-unknown"))?];
        let index = action.steps.len();
        action.steps.push(spec.command.to_owned());
        if !spec.fields.is_empty() {
            let settings = (spec.filter)(row.values)
                .as_ref()
                .and_then(auto_settings::filter_text)
                .ok_or_else(|| tr!("auto-preview-bad"))?;
            action.set_settings(index, &format!("filter:{settings}"));
        }
    }
    Ok(action)
}
