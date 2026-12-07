// Only the bundled grammar executes. Source is passed as a string argument to
// highlight(), never evaluated or inserted into a web view.
function reviewDeskTokens(source, language) {
  const html = hljs.highlight(source, {language, ignoreIllegals: true}).value;
  const pieces = html.split(/(<span class="[^"]*">|<\/span>)/g);
  const stack = [];
  const spans = [];
  const entities = {"&amp;": "&", "&lt;": "<", "&gt;": ">", "&quot;": '"', "&#x27;": "'"};
  function role(classes) {
    if (/comment|doctag/.test(classes)) return "comment";
    if (/string|regexp/.test(classes)) return "string";
    if (/keyword|literal|selector-tag/.test(classes)) return "keyword";
    if (/number/.test(classes)) return "number";
    if (/title|type|built_in/.test(classes)) return "type";
    if (/attr|property|variable|symbol|selector/.test(classes)) return "property";
    if (/meta|tag|name|section/.test(classes)) return "meta";
    return "plain";
  }
  for (const piece of pieces) {
    if (piece.startsWith('<span class="')) {
      stack.push(piece.slice(13, -2));
    } else if (piece === "</span>") {
      stack.pop();
    } else if (piece) {
      const text = piece.replace(/&(?:amp|lt|gt|quot|#x27);/g, entity => entities[entity]);
      // Prefer the innermost classified scope, while inheriting string/comment
      // color for unclassified nested scopes.
      let kind = "plain";
      for (let i = stack.length - 1; i >= 0 && kind === "plain"; i--) kind = role(stack[i]);
      const previous = spans[spans.length - 1];
      if (previous && previous.kind === kind) previous.text += text;
      else spans.push({text, kind});
    }
  }
  return JSON.stringify(spans);
}
