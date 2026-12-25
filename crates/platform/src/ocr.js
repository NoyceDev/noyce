ObjC.import('Vision');
function run(paths) {
  return paths.map((path) => {
    const request = $.VNRecognizeTextRequest.alloc.init;
    request.recognitionLevel = 0;
    request.usesLanguageCorrection = true;
    if (request.respondsToSelector('setAutomaticallyDetectsLanguage:')) request.automaticallyDetectsLanguage = true;
    const picture = $.VNImageRequestHandler.alloc.initWithURLOptions($.NSURL.fileURLWithPath(path), $());
    if (!picture.performRequestsError($.NSArray.arrayWithObject(request), null)) return '\f';
    const lines = [];
    const found = request.results;
    for (let at = 0; at < found.count; at += 1) {
      const best = found.objectAtIndex(at).topCandidates(1);
      if (best.count > 0) lines.push(ObjC.unwrap(best.objectAtIndex(0).string));
    }
    return `${lines.join('\n')}\f`;
  }).join('');
}
