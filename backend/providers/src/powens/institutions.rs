const DOMAINS: &[(&str, &str)] = &[
    ("de508df8-aa37-537e-a05f-1379526dfa84", "banquepopulaire.fr"),
    ("646e8e7f-0163-5d75-a95a-27438f82c1de", "bforbank.com"),
    ("f711dd7a-6289-5bda-b3a4-f2febda8c046", "bnpparibas.com"),
    ("07d76adf-ae35-5b38-aca8-67aafba13169", "boursorama.com"),
    ("13949b61-e3e6-50ed-9d82-451943ec35d0", "caisse-epargne.fr"),
    ("e9606d38-6b0f-5f76-b573-61a4d00a927d", "cic.fr"),
    ("d840908d-5157-5819-8296-474fa4534564", "credit-agricole.fr"),
    ("fc6e059f-c3e6-52d7-8139-6e5e0297fe24", "creditmutuel.fr"),
    ("b247dd6e-4ccc-598c-9f12-ea740465e2f0", "fortuneo.fr"),
    ("5b2ebdf0-9ab2-5e0d-a6d4-26c255f9d2d0", "hellobank.fr"),
    ("33f88657-7ab0-5dbe-b8c3-c98e614afc28", "labanquepostale.fr"),
    ("ad5928c7-89ce-5977-a66d-3360e3aa4029", "lcl.fr"),
    ("306b84f8-78ad-5a90-93ed-3e5cdb01344a", "monabanq.com"),
    ("1f6220d2-cc45-541e-b4ef-6a3c3dd92421", "n26.com"),
    ("8f2b0418-c344-574e-8438-fc0878ade068", "revolut.com"),
    (
        "f5c29767-1bc8-5337-9e4e-68a0fbd91c9a",
        "societegenerale.com",
    ),
    ("5b6a646f-893d-5235-a57d-4b072860363c", "traderepublic.com"),
];

pub(crate) fn domain(connector_uuid: &str) -> Option<&'static str> {
    DOMAINS
        .iter()
        .find(|(k, _)| *k == connector_uuid)
        .map(|(_, d)| *d)
}
