/** The action of a button that confirms a question. The question can appear under the pointer between the two clicks of a
 *  double click, so the second click is not an answer. A key or a screen reader press has `detail` 0 and passes. */
export const once = (run: () => unknown) => (e: { detail: number }) => {
  if (e.detail < 2) run();
};
