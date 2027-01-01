//! A sheet cut into cells again.

/// How a sheet is divided: from its upper left corner on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// A cell's width and height.
    pub cell: [u32; 2],
    /// Where the first cell begins.
    pub offset: [u32; 2],
    /// Pixels between two cells, across and down.
    pub gap: [u32; 2],
    /// How many columns and rows there are at most; 0 for as many as fit.
    pub count: [u32; 2],
}

/// The most cells a sheet is cut into.
pub const MOST_CELLS: usize = 10_000;

/// The cells of a sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cells {
    /// Columns and rows.
    pub count: [u32; 2],
    /// The corner of each, row by row.
    pub corners: Vec<[u32; 2]>,
}

impl Grid {
    /// The grid of `count` columns and rows that fills a sheet of `size`
    /// from `offset` on, with these gaps.
    #[must_use]
    pub fn by_count(size: [u32; 2], count: [u32; 2], offset: [u32; 2], gap: [u32; 2]) -> Self {
        let cell = [0, 1].map(|axis| {
            let count = count[axis].max(1);
            let room = size[axis].saturating_sub(offset[axis]);
            let gaps = gap[axis].saturating_mul(count - 1);
            (room.saturating_sub(gaps) / count).max(1)
        });
        Self {
            cell,
            offset,
            gap,
            count,
        }
    }

    /// The whole cells of this grid on a sheet of `size`. More than
    /// [`MOST_CELLS`] are not listed.
    #[must_use]
    pub fn cells(&self, size: [u32; 2]) -> Cells {
        let cell = self.cell.map(|side| side.max(1));
        let step = [0, 1].map(|axis| u64::from(cell[axis]) + u64::from(self.gap[axis]));
        let count = [0, 1].map(|axis| {
            let room = u64::from(size[axis]).saturating_sub(u64::from(self.offset[axis]));
            let fits = (room + u64::from(self.gap[axis])) / step[axis];
            let most = match self.count[axis] {
                0 => u64::MAX,
                count => u64::from(count),
            };
            // A gap as wide as the room is no cell.
            if room < u64::from(cell[axis]) {
                0
            } else {
                fits.min(most) as u32
            }
        });
        let corner = |column: u32, row: u32| {
            [
                self.offset[0] + (u64::from(column) * step[0]) as u32,
                self.offset[1] + (u64::from(row) * step[1]) as u32,
            ]
        };
        let corners = (0..count[1])
            .flat_map(|row| (0..count[0]).map(move |column| (column, row)))
            .take(MOST_CELLS)
            .map(|(column, row)| corner(column, row))
            .collect();
        Cells { count, corners }
    }

    /// The pixels of the cell at `corner`, out of a sheet of straight
    /// RGBA.
    #[must_use]
    pub fn take(&self, size: [u32; 2], rgba: &[u8], corner: [u32; 2]) -> Vec<u8> {
        let wide = self.cell[0] as usize * 4;
        let lines = corner[1] as usize..(corner[1] + self.cell[1]) as usize;
        lines
            .flat_map(|y| {
                let at = (y * size[0] as usize + corner[0] as usize) * 4;
                rgba.get(at..at + wide).unwrap_or_default().iter().copied()
            })
            .collect()
    }
}
