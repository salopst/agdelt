# Agdeltos icon coordinates

All dimensions are SVG userspace units, one unit per pixel at the stated size. Scratch origins are upper left. The paths below are the complete Recipe A contours. Recipe B modifies the left recess edge between 32% and 66% of the grid height with a quadratic curve. Its exact coordinates are in the SVGs.

| Grid | Stroke and nominal recess inset | Scratch x | Scratch y | Lengths |
|---|---|---|---|---|
| 16 | 1.5 | 6 | 7, 10 | 4, 3 |
| 24 | 2 | 9 | 9, 13, 17 | 5, 4, 3 |
| 32 | 2.5 | 12 | 11, 16, 21 | 8, 6, 4 |
| 48 | 3 | 17 | 17, 23, 29 | 13, 10, 7 |
| 128 | 8 | 45 | 45, 62, 79 | 36, 28, 20 |

## 16 px

| Path | Coordinates |
|---|---|
| Outer | `M6 1H10Q11 1 11.5 2L15 13Q15.6 15 13.5 15H2.5Q.4 15 1 13L4.5 2Q5 1 6 1Z` |
| Recess | `M6 2.5H10L13.5 13.5H2.5Z` |

## 24 px

| Path | Coordinates |
|---|---|
| Outer | `M8 2H16Q17 2 17.6 3.3L22 19.5Q22.6 22 20 22H4Q1.4 22 2 19.5L6.4 3.3Q7 2 8 2Z` |
| Recess | `M8.4 4H15.6L20 20H4Z` |

## 32 px

| Path | Coordinates |
|---|---|
| Outer | `M10.5 3H21.5Q23 3 24 5L29 25.5Q30 29 26.5 29H5.5Q2 29 3 25.5L8 5Q9 3 10.5 3Z` |
| Recess | `M10.5 5.5H21.5L26.5 26.5H5.5Z` |

## 48 px

| Path | Coordinates |
|---|---|
| Outer | `M16 4H32Q34.2 4 35.5 7L44 39Q45.2 44 40 44H8Q2.8 44 4 39L12.5 7Q13.8 4 16 4Z` |
| Recess | `M16 7H32L41 41H7Z` |

## 128 px

| Path | Coordinates |
|---|---|
| Outer | `M43 12H85Q91 12 94 19L116 102Q120 116 106 116H22Q8 116 12 102L34 19Q37 12 43 12Z` |
| Recess | `M43 20H85L108 108H20Z` |
