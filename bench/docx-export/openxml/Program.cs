using System;
using System.Linq;
using DocumentFormat.OpenXml;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;

var office2010 = args.FirstOrDefault() == "--office2010";
if (office2010)
    args = args.Skip(1).ToArray();
var validator = office2010
    ? new OpenXmlValidator(FileFormatVersions.Office2010)
    : new OpenXmlValidator();
int Validate(string path)
{
    try
    {
        using var document = WordprocessingDocument.Open(path, false);
        var errors = validator.Validate(document).ToList();
        foreach (var error in errors)
        {
            Console.Error.WriteLine($"{path} {error.ErrorType}: {error.Part?.Uri} {error.Path?.XPath} {error.Description}");
        }
        return errors.Count;
    }
    catch (Exception error)
    {
        Console.Error.WriteLine($"{path}: {error.Message}");
        return -1;
    }
}

if (args.Length == 0)
{
    while (Console.ReadLine() is { } path)
    {
        Console.WriteLine(Validate(path));
    }
    return 0;
}
var failed = false;
foreach (var path in args)
{
    var count = Validate(path);
    Console.WriteLine($"{path},{count}");
    failed |= count != 0;
}
return failed ? 1 : 0;
