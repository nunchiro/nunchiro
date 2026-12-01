- The Assistant can now write a file you name that is not there yet (for example "write the result to
  ~/work/plan/proposal.txt"): the access line for that file holds at once, without `/add-dir`, and nothing else in
  the file's folder is opened. The same holds for a folder you name that is still to be made.
- The Assistant's check for new room messages now runs without a question.
- A recursive listing (`ls -R`) of folders you gave the Assistant now runs without a question. It still asks with
  `-a`, with a path outside those folders, or when it would list a folder whose access you removed.
