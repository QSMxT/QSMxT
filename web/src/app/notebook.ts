/** A new, empty Jupyter notebook (the explorer's New notebook; the QSMxT page offers none). */
export const EMPTY_NOTEBOOK = JSON.stringify({
  cells: [{ cell_type: "code", source: [], metadata: {}, outputs: [], execution_count: null }],
  metadata: { kernelspec: { display_name: "Python 3", language: "python", name: "python3" }, language_info: { name: "python" } },
  nbformat: 4,
  nbformat_minor: 5,
}, null, 1);
